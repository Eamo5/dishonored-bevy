//! Scripted input for automated gameplay tests.
//!
//! `DH_SCRIPT="wait 2; tp 12 11 24 0 0; attack; wait 0.5; shot hit; log; exit"`
//!
//! Commands: `wait S`, `tp X Y Z YAW PITCH` (physics), `fly X Y Z YAW PITCH` (noclip),
//! `goto X Y Z [S]` (walk there over the navmesh), `gototask [N] [S]` (to the N-th objective
//! marker), `look YAW PITCH`, `tpnpc [D] [NAME|-] [PITCH]` (in front of the nearest hostile NPC), `krust [D] [N]` (hovering in front of the nearest river krust, or the N-th), `possess fish|krust|rat` (the nearest, at once), `prop [NAME]` (standing before the nearest loose prop), `explode [D]` (a grenade blast ahead), `flare [D] [BRIGHTNESS]` (a steady gameplay light ahead), `select POWER` (hold a power or item), `weapons` (the pistol and crossbow), `walk S`, `attack`, `clash` (a sword lock with the nearest guard), `block S`, `key K` (tap: E Z X F C Space 1-6),
//! `hold K S`, `rmb`, `rmbhold S`, `shot NAME`, `log`, `god`, `health N`, `npcidle` (the nearest
//! hostile character stands where it is, facing the player), `exit`.
//! Inputs are injected into Bevy's `ButtonInput` resources so gameplay code is untouched.

use crate::gameplay::PlayerStats;
use crate::npc::Npc;
use crate::player::Player;
use crate::GameState;
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};

pub struct ScriptPlugin;

impl Plugin for ScriptPlugin {
    fn build(&self, app: &mut App) {
        // (`DH_NOTARGET`: unseen from the start, until a script's `notarget 0`)
        if std::env::var("DH_NOTARGET").is_ok() {
            app.insert_resource(NoTarget);
        }
        if let Ok(s) = std::env::var("DH_SCRIPT") {
            let cmds: Vec<Vec<String>> = s
                .split(';')
                .map(|c| c.split_whitespace().map(|x| x.to_string()).collect::<Vec<_>>())
                .filter(|c| !c.is_empty())
                .collect();
            app.insert_resource(Scripted);
            app.insert_resource(Script { cmds, idx: 0, timer: 0.0, started: false, held: Vec::new(), dir: std::env::var("DH_SHOT_DIR").unwrap_or_else(|_| "cache/shots".into()), god: false });
            app.init_resource::<Goto>();
            app.init_resource::<CamAt>();
            app.init_resource::<CamPos>();
            app.add_systems(PreUpdate, (script_goto, run_script).chain().after(bevy::input::InputSystems).before(crate::bindings::update_acts).run_if(in_state(GameState::InGame)));
            app.add_systems(PostUpdate, cam_at.after(bevy::transform::TransformSystems::Propagate).run_if(in_state(GameState::InGame)));
        }
    }
}

/// `camat NAME [D] [SIDE]`: the view held D metres in front of a character's face (rides and
/// scenes notwithstanding), looking at it; `camat -` lets go.
#[derive(Resource, Default)]
struct CamAt(Option<(String, f32, f32)>);

/// `campos X Y Z YAW PITCH`: the view held at a point (rides and scenes notwithstanding);
/// `campos -` lets go.
#[derive(Resource, Default)]
struct CamPos(Option<Transform>);

fn cam_at(
    (cam_at, cam_pos): (Res<CamAt>, Res<CamPos>),
    npcs: Query<(&crate::npc::Npc, &crate::npc::NpcRig, &GlobalTransform, Has<crate::facefx::FaceAnim>)>,
    joints: Query<&GlobalTransform, (Without<crate::npc::Npc>, Without<crate::player::PlayerCamera>)>,
    mut cams: Query<&mut GlobalTransform, (With<crate::player::PlayerCamera>, Without<crate::npc::Npc>)>,
    player: Query<&Transform, With<crate::player::Player>>,
) {
    if let Some(t) = cam_pos.0 {
        for mut g in &mut cams {
            *g = GlobalTransform::from(t);
        }
        return;
    }
    let Some((name, d, side)) = cam_at.0.as_ref() else { return };
    // (the one speaking, among those of that name)
    let Some((npc, rig, nt, _)) = npcs.iter().filter(|(n, _, _, _)| n.name.contains(name.as_str()) || n.pawn.contains(name.as_str())).max_by_key(|(n, _, _, speaking)| (*speaking, n.aim.is_some() || n.gun_hold > 0.0)) else { return };
    let head = rig.joint("head_jnt").and_then(|j| joints.get(j).ok()).map(|g| g.translation()).unwrap_or(nt.translation() + Vec3::Y * 1.6);
    // (from where Corvo stands: whom they speak to)
    let fwd = player.single().ok().map(|p| (p.translation + Vec3::Y * 0.7 - head).with_y(0.0).normalize_or_zero()).filter(|v| *v != Vec3::ZERO).unwrap_or(npc.forward());
    let eye = head + (Quat::from_rotation_y(*side) * fwd) * *d + Vec3::Y * 0.03;
    let t = Transform::from_translation(eye).looking_at(head + Vec3::Y * 0.02, Vec3::Y);
    for mut g in &mut cams {
        *g = GlobalTransform::from(t);
    }
}

/// `goto X Y Z [secs]`: walk there over the level's navmesh (the script waits until there, or
/// the time is up).
#[derive(Resource, Default)]
struct Goto {
    goal: Option<Vec3>,
    left: f32,
    path: Vec<Vec3>,
    repath: f32,
    /// where it last made headway, how long since, and what it tried
    last: Vec3,
    stuck: f32,
    tries: u32,
    /// facing something to use (yaw, pitch) for a moment
    face: Option<(f32, f32, f32)>,
    /// (`gototask`) take or use what is at the goal on arrival; the press pending
    take: bool,
    take_pickup: Option<u32>,
    take_actor: Option<u32>,
    use_in: Option<f32>,
    /// how long [F] is held for it (a body is lifted by a hold)
    use_hold: f32,
}

fn script_goto(
    time: Res<Time<Real>>,
    mut goto: ResMut<Goto>,
    mut script: ResMut<Script>,
    grid: Option<Res<crate::navmesh::NavGrid>>,
    mut player: Query<(&mut Player, &Transform)>,
    doors: Query<&GlobalTransform, With<crate::interact::Door>>,
    things: Query<(&Transform, Option<&crate::interact::Pickup>, Option<&crate::interact::Usable>), Or<(With<crate::interact::Pickup>, With<crate::interact::Usable>)>>,
    rigs: Query<&crate::usables::UsableRig>,
    (npcs, vm): (Query<(&Npc, &Transform, Option<&crate::npc::FromSpawner>), Without<Player>>, Option<Res<crate::kismet::Vm>>),
) {
    // arrived where something is to be taken or used: facing it, then [F]
    if let Some(left) = goto.use_in {
        let Ok((mut p, _)) = player.single_mut() else { return };
        if let Some((yaw, pitch, _)) = goto.face {
            p.yaw = yaw;
            p.pitch = pitch;
        }
        let left = left - time.delta_secs();
        if left <= 0.0 {
            script.held.push((Input::Key(KeyCode::KeyF), goto.use_hold.max(0.05)));
            goto.use_in = None;
            goto.face = None;
        } else {
            goto.use_in = Some(left);
        }
        return;
    }
    let Some(goal) = goto.goal else { return };
    let Ok((mut p, t)) = player.single_mut() else { return };
    let dt = time.delta_secs();
    goto.left -= dt;
    let feet = t.translation - Vec3::Y * (crate::player::STAND_HALF + crate::player::RADIUS);
    let there = feet.with_y(0.0).distance(goal.with_y(0.0)) < 0.6 && (feet.y - goal.y).abs() < 2.0;
    if there || goto.left <= 0.0 {
        info!("script: goto {goal} {} at {feet}", if there { "arrived" } else { "gave up" });
        goto.goal = None;
        script.timer = 0.0;
        script.held.retain(|(i, _)| *i != Input::Key(KeyCode::KeyW));
        // (a task's thing: taken or used)
        if std::mem::take(&mut goto.take) {
            let eye = t.translation + Vec3::Y * crate::player::STAND_EYE;
            // (the task's own pickup, else what is nearest)
            let (want, actor) = (goto.take_pickup.take(), goto.take_actor.take());
            let own = want
                .and_then(|i| things.iter().find(|(_, p, _)| p.is_some_and(|p| p.index == i)).map(|(x, _, _)| x.translation))
                .or_else(|| actor.and_then(|a| rigs.iter().find(|r| r.actor() == Some(a)).map(|r| r.center())))
                .or_else(|| actor.and_then(|a| things.iter().find(|(_, p, u)| p.is_none() && u.is_some_and(|u| u.actor == a)).map(|(x, _, _)| x.translation)))
                // (a character: spoken to, facing its chest)
                .or_else(|| {
                    let s = actor.and_then(|a| vm.as_ref()?.g.actors.get(a as usize)?.spawner)?;
                    npcs.iter().find(|(n, _, f)| !n.is_down() && f.is_some_and(|f| f.0 == s)).map(|(_, nt, _)| nt.translation + Vec3::Y * 0.5)
                })
                .filter(|x| x.distance(eye) < 2.5);
            // (a body: lifted, [Use] held on it)
            let body = actor
                .and_then(|a| vm.as_ref()?.g.actors.get(a as usize)?.spawner)
                .and_then(|s| npcs.iter().find(|(n, _, f)| n.is_down() && f.is_some_and(|f| f.0 == s)))
                .map(|(_, nt, _)| nt.translation - Vec3::Y * 0.75)
                .filter(|x| own.is_none() && x.distance(eye) < 2.5);
            goto.use_hold = if body.is_some() { 0.6 } else { 0.05 };
            let own = own.or(body);
            if let Some(at) = own.or_else(|| things.iter().map(|(x, _, _)| x.translation).filter(|x| x.distance(goal) < 2.5).min_by(|a, b| a.distance(goal).total_cmp(&b.distance(goal)))) {
                let to = at - eye;
                goto.face = Some(((-to.x).atan2(-to.z), (to.y / to.length().max(1e-3)).asin(), 1.0));
                goto.use_in = Some(0.3);
                script.timer = 1.0;
                info!("script: goto takes what is at {at:.2}");
            }
        }
        return;
    }
    goto.repath -= dt;
    if goto.path.is_empty() || goto.repath <= 0.0 {
        goto.repath = 1.0;
        goto.path = grid.as_ref().and_then(|g| g.path(feet, goal)).unwrap_or_else(|| vec![goal]);
        if std::env::var("DH_GOTO_LOG").is_ok() {
            info!("script: goto from {feet}: {:?}", goto.path.iter().take(6).collect::<Vec<_>>());
        }
    }
    while goto.path.len() > 1 && feet.with_y(0.0).distance(goto.path[0].with_y(0.0)) < 0.5 {
        goto.path.remove(0);
    }
    let d = (goto.path[0] - feet).with_y(0.0);
    if let Some((yaw, pitch, left)) = goto.face {
        p.yaw = yaw;
        p.pitch = pitch;
        goto.face = (left > dt).then_some((yaw, pitch, left - dt));
    } else if d.length() > 0.05 {
        p.yaw = (-d.x).atan2(-d.z);
    }
    // held up (a shut door, boards across the way): use what's ahead, then swing at it
    if feet.distance(goto.last) > 0.3 {
        goto.last = feet;
        goto.stuck = 0.0;
    } else {
        goto.stuck += dt;
    }
    if goto.stuck > 1.5 {
        goto.stuck = 0.0;
        goto.tries += 1;
        // (a ledge above: jump and climb onto it)
        let what = match goto.tries % 5 {
            1 => {
                // (facing the nearest door, if one is at hand)
                let eye = t.translation + Vec3::Y * crate::player::STAND_EYE;
                if let Some(at) = doors.iter().map(|g| g.translation() + Vec3::Y * 1.0).filter(|d| d.distance(eye) < 3.0).min_by(|a, b| a.distance(eye).total_cmp(&b.distance(eye))) {
                    let to = at - eye;
                    p.yaw = (-to.x).atan2(-to.z);
                    p.pitch = (to.y / to.length().max(1e-3)).asin();
                    goto.face = Some((p.yaw, p.pitch, 0.6));
                    script.held.push((Input::Key(KeyCode::KeyF), 0.05));
                    info!("script: goto held up at {feet:.2}: use (door at {at:.2})");
                    return;
                }
                script.held.push((Input::Key(KeyCode::KeyF), 0.05));
                "use"
            }
            // (a swing at what blocks the way; not with a friend at hand: the walk to Teague Martin
            // assassinated him, and the mission was lost)
            2 if npcs.iter().any(|(n, nt, _)| !n.is_down() && !n.hostile() && nt.translation.distance(t.translation) < 3.5) => "nothing (a friend at hand)",
            2 => {
                script.held.push((Input::Mouse(MouseButton::Left), 0.05));
                "attack"
            }
            // (something in the way, a door swung across a corridor: step around it)
            3 => {
                script.held.push((Input::Key(KeyCode::KeyA), 0.9));
                "step left"
            }
            4 => {
                script.held.push((Input::Key(KeyCode::KeyD), 1.8));
                "step right"
            }
            _ => {
                // (held: a ledge out of reach from the ground is caught in the air)
                script.held.push((Input::Key(KeyCode::Space), 0.7));
                "jump"
            }
        };
        p.pitch = -0.2;
        let near = npcs.iter().filter(|(n, _, _)| !n.is_down()).map(|(n, nt, _)| (nt.translation.distance(t.translation), n.hostile())).min_by(|a, b| a.0.total_cmp(&b.0));
        info!("script: goto held up at {feet:.2}: {what} (nearest character {near:.2?})");
    }
    match script.held.iter_mut().find(|(i, _)| *i == Input::Key(KeyCode::KeyW)) {
        Some(h) => h.1 = 0.2,
        None => script.held.push((Input::Key(KeyCode::KeyW), 0.2)),
    }
}

/// Present while a test script drives the game: gameplay treats input as focused without
/// grabbing the OS cursor, and real mouse/keyboard input is ignored.
#[derive(Resource)]
pub struct Scripted;

/// (tests) Corvo unseen by the characters (`notarget`, as `DH_NOTARGET` from the start).
#[derive(Resource)]
pub struct NoTarget;

#[derive(Resource)]
struct Script {
    cmds: Vec<Vec<String>>,
    idx: usize,
    timer: f32,
    started: bool,
    /// (key or mouse, remaining seconds)
    held: Vec<(Input, f32)>,
    dir: String,
    god: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Input {
    Key(KeyCode),
    Mouse(MouseButton),
}

fn key_of(s: &str) -> Option<KeyCode> {
    Some(match s.to_ascii_lowercase().as_str() {
        "e" => KeyCode::KeyE,
        "alt" => KeyCode::AltLeft,
        "z" => KeyCode::KeyZ,
        "x" => KeyCode::KeyX,
        "f" => KeyCode::KeyF,
        "c" => KeyCode::KeyC,
        "v" => KeyCode::KeyV,
        "w" => KeyCode::KeyW,
        "a" => KeyCode::KeyA,
        "s" => KeyCode::KeyS,
        "d" => KeyCode::KeyD,
        "q" => KeyCode::KeyQ,
        "r" => KeyCode::KeyR,
        "shift" => KeyCode::ShiftLeft,
        "ctrl" => KeyCode::ControlLeft,
        "space" => KeyCode::Space,
        "esc" | "escape" => KeyCode::Escape,
        "enter" => KeyCode::Enter,
        "up" => KeyCode::ArrowUp,
        "down" => KeyCode::ArrowDown,
        "left" => KeyCode::ArrowLeft,
        "right" => KeyCode::ArrowRight,
        "f5" => KeyCode::F5,
        "f9" => KeyCode::F9,
        "1" => KeyCode::Digit1,
        "2" => KeyCode::Digit2,
        "3" => KeyCode::Digit3,
        "4" => KeyCode::Digit4,
        "5" => KeyCode::Digit5,
        "6" => KeyCode::Digit6,
        "7" => KeyCode::Digit7,
        "8" => KeyCode::Digit8,
        "9" => KeyCode::Digit9,
        "0" => KeyCode::Digit0,
        "t" => KeyCode::KeyT,
        "j" => KeyCode::KeyJ,
        "tab" => KeyCode::Tab,
        // (any other bindable key by its name: `KeyG`, `F2`, `Numpad4`)
        other => return crate::bindings::SUPPORTED.iter().copied().find(|k| crate::bindings::key_name(*k).eq_ignore_ascii_case(other) || crate::bindings::key_name(*k).eq_ignore_ascii_case(&format!("key{other}"))),
    })
}

#[allow(clippy::too_many_arguments)]
fn run_script(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut script: ResMut<Script>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
    (mut stats, attrs): (ResMut<PlayerStats>, Res<crate::gamedata::Attrs>),
    mut player: Query<(&mut Player, &mut Transform)>,
    npcs: Query<(&Npc, &Transform, Option<&crate::interact::Usable>), Without<Player>>,
    pickups: Query<(&Transform, &crate::interact::Pickup), (Without<Player>, Without<Npc>)>,
    doors: Query<&GlobalTransform, With<crate::interact::Door>>,
    usables: Query<&Transform, (With<crate::interact::Usable>, Without<Player>, Without<Npc>, Without<crate::interact::Pickup>)>,
    (mut exit, mut fx, mut vm): (MessageWriter<AppExit>, MessageWriter<crate::particles::SpawnEffect>, Option<ResMut<crate::kismet::Vm>>),
    (diag, data, rapier, mut explosions, player_ent): (Res<bevy::diagnostic::DiagnosticsStore>, Res<crate::gamedata::Data>, bevy_rapier3d::prelude::ReadRapierContext, MessageWriter<crate::gadgets::Explosion>, Query<Entity, With<Player>>),
    (mut powers, warming, swim, npc_ents, focus, pockets, krusts, strikeables, fish, (hosts, possession), (props, level, traps, mut devices, usable_rigs)): (
        ResMut<crate::powers::Powers>,
        Option<Res<crate::warmup::Warmup>>,
        Res<crate::swim::Swim>,
        Query<(Entity, &Npc, &Transform), Without<Player>>,
        Res<crate::interact::InteractFocus>,
        Query<(&crate::pickpocket::Pocket, &Transform), (Without<Player>, Without<Npc>)>,
        Query<(&crate::krust::Krust, &GlobalTransform)>,
        Query<(&crate::gameplay::Strikeable, &GlobalTransform)>,
        Query<(&crate::fish::Fish, &Transform), (Without<Player>, Without<Npc>)>,
        (Query<(Entity, &crate::possession::Host, &GlobalTransform)>, Res<crate::possession::Possession>),
        (Query<(&crate::props::Prop, &Transform), (Without<Player>, Without<Npc>)>, Option<Res<crate::level::LevelInfo>>, Query<(&crate::traps::TrapPart, &Transform), (Without<Player>, Without<Npc>)>, ResMut<crate::security::Devices>, Query<&crate::usables::UsableRig>),
    ),
) {
    let dt = time.delta_secs();
    // the level isn't shown yet
    if warming.is_some() {
        return;
    }
    if !script.started {
        // give the world a moment to settle (colliders, uploads)
        script.timer += dt;
        if script.timer < 1.5 {
            return;
        }
        script.started = true;
        script.timer = 0.0;
    }
    // drop real input so whoever is at the machine can't disturb the run
    let held_keys: Vec<KeyCode> = script.held.iter().filter_map(|(i, _)| if let Input::Key(k) = i { Some(*k) } else { None }).collect();
    let held_mouse: Vec<MouseButton> = script.held.iter().filter_map(|(i, _)| if let Input::Mouse(m) = i { Some(*m) } else { None }).collect();
    // (the scripts' pad's presses are theirs too: `pad`)
    let real_keys: Vec<KeyCode> = keys.get_pressed().chain(keys.get_just_released()).copied().filter(|k| !held_keys.contains(k) && !crate::pad::holds_key(*k)).collect();
    for k in real_keys {
        keys.reset(k);
    }
    let real_mouse: Vec<MouseButton> = mouse.get_pressed().chain(mouse.get_just_released()).copied().filter(|m| !held_mouse.contains(m) && !crate::pad::holds_mouse(*m)).collect();
    for m in real_mouse {
        mouse.reset(m);
    }
    if script.god && stats.game_over.is_none() {
        stats.health = stats.max_health;
        stats.dead = false;
    }
    // held inputs
    let mut still = Vec::new();
    for (inp, t) in std::mem::take(&mut script.held) {
        let t = t - dt;
        if t > 0.0 {
            match inp {
                Input::Key(k) => keys.press(k),
                Input::Mouse(m) => mouse.press(m),
            }
            still.push((inp, t));
        } else {
            match inp {
                Input::Key(k) => keys.release(k),
                Input::Mouse(m) => mouse.release(m),
            }
        }
    }
    script.held = still;
    if script.timer > 0.0 {
        script.timer -= dt;
        return;
    }
    let Some(cmd) = script.cmds.get(script.idx).cloned() else { return };
    script.idx += 1;
    let f = |i: usize| cmd.get(i).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
    let Ok((mut p, mut t)) = player.single_mut() else { return };
    match cmd[0].as_str() {
        "wait" => script.timer = f(1),
        "dive" => {
            // (tests) dive: Corvo under the water nearest him, 1.5 m down
            let at = t.translation;
            commands.queue(move |w: &mut World| {
                let Some(to) = w.get_resource::<crate::swim::Waters>().and_then(|ws| ws.under_near(at)) else {
                    info!("script: dive: no water");
                    return;
                };
                let mut q = w.query_filtered::<&mut Transform, With<crate::player::Player>>();
                if let Some(mut pt) = q.iter_mut(w).next() {
                    pt.translation = to;
                }
                info!("script: dive to {to:.2}");
            });
        }
        "goto" => {
            let goal = Vec3::new(f(1), f(2), f(3));
            let secs = if cmd.len() > 4 { f(4) } else { 60.0 };
            commands.queue(move |w: &mut World| {
                let mut g = w.resource_mut::<Goto>();
                g.goal = Some(goal);
                g.left = secs;
                g.path.clear();
            });
            script.timer = secs + 1.0;
        }
        "save" | "load" => {
            // save N / load N: a save slot (resume a long test from where it got to)
            let slot = f(1) as usize;
            let save = cmd[0] == "save";
            commands.queue(move |w: &mut World| {
                if save {
                    w.write_message(crate::save::SaveRequest(slot));
                } else {
                    w.write_message(crate::save::LoadRequest(slot));
                }
            });
            script.timer = if save { 1.0 } else { 3.0 };
        }
        "campos" => {
            let t = (cmd.get(1).map(|v| v.as_str()) != Some("-")).then(|| Transform::from_translation(Vec3::new(f(1), f(2), f(3))).with_rotation(Quat::from_euler(EulerRot::YXZ, f(4), f(5), 0.0)));
            commands.queue(move |w: &mut World| {
                w.resource_mut::<CamPos>().0 = t;
            });
        }
        "camat" => {
            let target = cmd.get(1).cloned().filter(|n| n != "-");
            let d = if cmd.len() > 2 { f(2) } else { 0.6 };
            let side = f(3);
            commands.queue(move |w: &mut World| {
                w.resource_mut::<CamAt>().0 = target.map(|n| (n, d, side));
            });
        }
        "gototask" => {
            // gototask [N] [SECS]: walk to the N-th objective marker
            let pick = f(1) as usize;
            let secs = if cmd.len() > 2 { f(2) } else { 90.0 };
            commands.queue(move |w: &mut World| {
                let mut found: Vec<(bool, u32, Vec3)> = w.query::<(&crate::npc::FromSpawner, &Transform, &crate::npc::Npc)>().iter(w).map(|(f, t, n)| (n.is_down(), f.0, t.translation)).collect();
                // (as the marker has it: one standing first, else one who is down)
                found.sort_by_key(|x| x.0);
                let npcs: Vec<(u32, Vec3)> = found.into_iter().map(|(_, s, p)| (s, p)).collect();
                let items: Vec<(u32, Vec3)> = w.query::<(&crate::interact::Pickup, &Transform)>().iter(w).map(|(p, t)| (p.index, t.translation)).collect();
                let pts = w
                    .get_resource::<crate::kismet::Vm>()
                    .map(|vm| crate::markers::task_targets(vm, |s| npcs.iter().find(|(f, _)| *f == s).map(|(_, p)| *p), |i| items.iter().find(|(k, _)| *k == i).map(|(_, p)| *p)))
                    .unwrap_or_default();
                match pts.get(pick).map(|m| (m.at, m.pickup, m.actor)) {
                    Some((p, pickup, actor)) => {
                        info!("script: goto task marker {pick} at {p:.2}");
                        let mut g = w.resource_mut::<Goto>();
                        g.goal = Some(p - Vec3::Y * 0.5);
                        g.left = secs;
                        g.path.clear();
                        g.take = true;
                        g.take_pickup = pickup;
                        g.take_actor = Some(actor);
                    }
                    None => {
                        info!("script: no task marker {pick} (of {})", pts.len());
                        w.resource_mut::<Script>().timer = 0.0;
                    }
                }
            });
            script.timer = secs + 1.0;
        }
        "hoptask" => {
            // (tests) hoptask [N|main]: Corvo put down 0.8 m short of the N-th objective marker (on
            // his way to it; `main`: the first not optional), then he takes or uses what is there
            // (as gototask, without the walk)
            let main = cmd.get(1).is_some_and(|a| a == "main");
            let mut pick = if main { 0 } else { f(1) as usize };
            let here = t.translation;
            commands.queue(move |w: &mut World| {
                let mut found: Vec<(bool, u32, Vec3)> = w.query::<(&crate::npc::FromSpawner, &Transform, &crate::npc::Npc)>().iter(w).map(|(f, t, n)| (n.is_down(), f.0, t.translation)).collect();
                // (as the marker has it: one standing first, else one who is down)
                found.sort_by_key(|x| x.0);
                let npcs: Vec<(u32, Vec3)> = found.into_iter().map(|(_, s, p)| (s, p)).collect();
                let items: Vec<(u32, Vec3)> = w.query::<(&crate::interact::Pickup, &Transform)>().iter(w).map(|(p, t)| (p.index, t.translation)).collect();
                let pts = w
                    .get_resource::<crate::kismet::Vm>()
                    .map(|vm| crate::markers::task_targets(vm, |s| npcs.iter().find(|(f, _)| *f == s).map(|(_, p)| *p), |i| items.iter().find(|(k, _)| *k == i).map(|(_, p)| *p)))
                    .unwrap_or_default();
                if main {
                    pick = pts.iter().position(|m| !m.optional && !m.optional_task).or_else(|| pts.iter().position(|m| !m.optional)).unwrap_or(0);
                }
                if let Some(m) = pts.get(pick) {
                    let actor = w.get_resource::<crate::kismet::Vm>().and_then(|vm| vm.g.actors.get(m.actor as usize).map(|a| a.name.clone())).unwrap_or_default();
                    info!("script: task marker {pick} is \"{}\" ({actor})", m.name);
                }
                match pts.get(pick).map(|m| (m.at, m.pickup, m.actor)) {
                    Some((p, pickup, actor)) => {
                        let back = (here - p).with_y(0.0).normalize_or(Vec3::X);
                        // (onto the walkable floor nearest that, where there is one)
                        let half = crate::player::STAND_HALF + crate::player::RADIUS;
                        let want = p + back * 0.8;
                        let to = w.get_resource::<crate::navmesh::NavGrid>().and_then(|g| g.snap(want - Vec3::Y * 0.5, 3.0)).map(|f| f + Vec3::Y * (half + 0.05)).unwrap_or(want + Vec3::Y * 0.6);
                        info!("script: hop to task marker {pick} at {p:.2} (to {to:.2})");
                        if let Some((mut pt, mut pl)) = w.query::<(&mut Transform, &mut Player)>().iter_mut(w).next() {
                            pt.translation = to;
                            pl.velocity = Vec3::ZERO;
                            pl.noclip = false;
                        }
                        let mut g = w.resource_mut::<Goto>();
                        g.goal = Some(p - Vec3::Y * 0.5);
                        g.left = 6.0;
                        g.path.clear();
                        g.take = true;
                        g.take_pickup = pickup;
                        g.take_actor = Some(actor);
                    }
                    None => {
                        // (none yet: a moment for the scripts to set one, a new map to load)
                        info!("script: no task marker {pick} (of {})", pts.len());
                        w.resource_mut::<Script>().timer = 3.0;
                    }
                }
            });
            script.timer = 7.0;
        }
        "tp" | "fly" => {
            t.translation = Vec3::new(f(1), f(2), f(3));
            p.yaw = f(4);
            p.pitch = f(5);
            p.velocity = Vec3::ZERO;
            p.noclip = cmd[0] == "fly";
            info!("script: {} to {}", cmd[0], t.translation);
        }
        "under" => {
            // (tests) under: what Corvo stands on (the collider below him, its components)
            let (Ok(ctx), Ok(pe)) = (rapier.single(), player_ent.single()) else { return };
            let filter = bevy_rapier3d::prelude::QueryFilter::default().exclude_collider(pe).exclude_sensors();
            if let Some((e, toi)) = ctx.cast_ray(t.translation, Vec3::NEG_Y, 4.0, true, filter) {
                info!("script: under at {toi:.3} m: {e:?}");
                commands.queue(move |w: &mut World| {
                    let names: Vec<String> = w.inspect_entity(e).map(|it| it.map(|c| c.name().to_string()).collect()).unwrap_or_default();
                    let parent = w.get::<ChildOf>(e).map(|c| c.parent());
                    let li = w.get::<crate::level::LevelInstance>(e).map(|l| l.index).or_else(|| parent.and_then(|p| w.get::<crate::level::LevelInstance>(p).map(|l| l.index)));
                    let tr = w.get::<GlobalTransform>(e).map(|g| g.translation());
                    info!("script: under {e:?} instance {li:?} at {tr:?} parent {parent:?}: {}", names.join(", "));
                });
            } else {
                info!("script: under nothing");
            }
        }
        "spotlit" => {
            // (tests) spotlit [D]: the nearest dominant spot light that casts characters' shadows:
            // the nearest hostile character stood where its cone's axis meets the floor, Corvo D m
            // (default 4) on along the light's way, looking at it (its shadow falls his way)
            let d = if cmd.len() > 1 { f(1) } else { 4.0 };
            let (Some(l), Ok(ctx), Ok(pe)) = (level.as_ref(), rapier.single(), player_ent.single()) else { return };
            let world = bevy_rapier3d::prelude::QueryFilter::default().exclude_collider(pe).exclude_sensors().groups(bevy_rapier3d::prelude::CollisionGroups::new(bevy_rapier3d::prelude::Group::ALL, crate::level::GROUP_WORLD));
            let here = t.translation;
            let best = l
                .scene
                .lights
                .iter()
                .filter(|x| x.enabled && x.dominant && x.shadows && x.kind == dhcook::format::LightKind::Spot)
                .filter_map(|x| {
                    let pos = Vec3::from(x.position);
                    let dir = Vec3::from(x.direction).normalize_or_zero();
                    let (_, toi) = ctx.cast_ray(pos, dir, x.radius, true, world)?;
                    let hit = pos + dir * toi;
                    (hit.y < pos.y - 1.5).then_some((pos, dir, hit))
                })
                .min_by(|a, b| a.2.distance(here).total_cmp(&b.2.distance(here)));
            let Some((pos, dir, hit)) = best else {
                info!("script: no spot-lit floor");
                return;
            };
            // (around it, from the shadow's side: a floor, room to stand and a clear view of it)
            let way = dir.with_y(0.0).normalize_or(Vec3::Z);
            let body = bevy_rapier3d::prelude::Collider::capsule_y(crate::player::STAND_HALF, crate::player::RADIUS * 0.9);
            let mut spot_at = None;
            'find: for k in 0..12 {
                let turn = Quat::from_rotation_y(((k + 1) / 2) as f32 * if k % 2 == 0 { 0.5 } else { -0.5 });
                for dd in [d, d * 0.75, d * 1.25] {
                    let c = hit + turn * way * dd + Vec3::Y * 1.5;
                    let Some((_, toi)) = ctx.cast_ray(c, Vec3::NEG_Y, 4.0, true, world) else { continue };
                    let stand = Vec3::new(c.x, c.y - toi + crate::player::STAND_HALF + crate::player::RADIUS + 0.04, c.z);
                    let mut blocked = false;
                    ctx.intersect_shape(stand + Vec3::Y * 0.1, Quat::IDENTITY, &*body.raw, world, |_| {
                        blocked = true;
                        false
                    });
                    let eye = stand + Vec3::Y * crate::player::STAND_EYE;
                    let to = hit + Vec3::Y * 0.6 - eye;
                    if !blocked && ctx.cast_ray(eye, to.normalize_or_zero(), to.length() - 0.1, true, world).is_none() {
                        spot_at = Some(stand);
                        break 'find;
                    }
                }
            }
            let Some(stand_at) = spot_at else {
                info!("script: no clear view of the spot-lit floor at {hit:.2}");
                return;
            };
            t.translation = stand_at;
            p.velocity = Vec3::ZERO;
            p.noclip = false;
            let to = hit + Vec3::Y * 0.6 - (t.translation + Vec3::Y * crate::player::STAND_EYE);
            p.yaw = (-to.x).atan2(-to.z);
            p.pitch = (to.y / to.length().max(1e-3)).asin();
            let stand = hit + Vec3::Y * (crate::npc::NPC_HALF + crate::npc::NPC_RADIUS);
            commands.queue(move |w: &mut World| {
                let mut q = w.query::<(&Npc, &mut Transform)>();
                if let Some((n, mut nt)) = q.iter_mut(w).filter(|(n, _)| !n.is_down() && n.hostile()).min_by(|a, b| a.1.translation.distance(stand).total_cmp(&b.1.translation.distance(stand))) {
                    info!("script: {} stood in the light at {stand:.2}", n.name);
                    nt.translation = stand;
                }
            });
            info!("script: spot at {pos:.2} lights the floor at {hit:.2}; Corvo at {:.2}", t.translation);
        }
        "keyhole" => {
            // (tests) keyhole [D]: Corvo stands D m (default 0.8) before the nearest keyhole, on
            // his side of its door, looking at it
            let d = if cmd.len() > 1 { f(1) } else { 0.8 };
            let near = level.as_ref().and_then(|l| l.scene.keyholes.iter().min_by(|a, b| Vec3::from(a.center).distance(t.translation).total_cmp(&Vec3::from(b.center).distance(t.translation))).cloned());
            let (Some(k), Ok(ctx), Ok(pe)) = (near, rapier.single(), player_ent.single()) else { return };
            let c = Vec3::from(k.center);
            let n = Vec3::from(k.normal).with_y(0.0).normalize_or(Vec3::X);
            let side = if (t.translation - c).dot(n) < 0.0 { -n } else { n };
            let at = c + side * d;
            let world = bevy_rapier3d::prelude::QueryFilter::default().exclude_collider(pe).exclude_sensors().groups(bevy_rapier3d::prelude::CollisionGroups::new(bevy_rapier3d::prelude::Group::ALL, crate::level::GROUP_WORLD));
            let floor = ctx.cast_ray(at + Vec3::Y * 0.5, Vec3::NEG_Y, 3.0, true, world).map(|(_, toi)| at.y + 0.5 - toi).unwrap_or(at.y - 1.0);
            t.translation = Vec3::new(at.x, floor + crate::player::STAND_HALF + crate::player::RADIUS + 0.04, at.z);
            p.velocity = Vec3::ZERO;
            p.noclip = false;
            let to = c - (t.translation + Vec3::Y * crate::player::STAND_EYE);
            p.yaw = (-to.x).atan2(-to.z);
            p.pitch = (to.y / to.length().max(1e-3)).asin();
            info!("script: before the keyhole of {} at {c:.2}", k.actor);
        }
        "hideout" => {
            // (tests) hideout: Corvo crouched in the nearest hideout (`DisHideoutVolume`: under a
            // table, a bed), on its floor
            let centre = level.as_ref().and_then(|l| {
                l.scene
                    .volumes
                    .iter()
                    .filter(|v| v.kind == "DisHideoutVolume")
                    .filter_map(|v| {
                        let pts: Vec<Vec3> = v.hulls.iter().flatten().map(|q| Vec3::from(*q)).collect();
                        (!pts.is_empty()).then(|| pts.iter().copied().sum::<Vec3>() / pts.len() as f32)
                    })
                    .min_by(|a, b| a.distance(t.translation).total_cmp(&b.distance(t.translation)))
            });
            let (Some(c), Ok(ctx), Ok(pe)) = (centre, rapier.single(), player_ent.single()) else { return };
            let world = bevy_rapier3d::prelude::QueryFilter::default().exclude_collider(pe).exclude_sensors().groups(bevy_rapier3d::prelude::CollisionGroups::new(bevy_rapier3d::prelude::Group::ALL, crate::level::GROUP_WORLD));
            let floor = ctx.cast_ray(c, Vec3::NEG_Y, 3.0, true, world).map(|(_, toi)| c.y - toi).unwrap_or(c.y - 0.5);
            t.translation = Vec3::new(c.x, floor + crate::player::CROUCH_HALF + crate::player::RADIUS + 0.04, c.z);
            p.velocity = Vec3::ZERO;
            p.noclip = false;
            p.crouched = true;
            commands.queue(move |w: &mut World| {
                w.entity_mut(pe).insert(bevy_rapier3d::prelude::Collider::capsule_y(crate::player::CROUCH_HALF, crate::player::RADIUS));
            });
            info!("script: in the hideout at {:.2}", t.translation);
        }
        "rise" => {
            // (tests) rise D [drop]: Corvo lifted D m where he stands, held there (as `fly`), or
            // let fall from there
            t.translation.y += f(1);
            p.velocity = Vec3::ZERO;
            let drop = cmd.get(2).is_some_and(|s| s == "drop");
            p.noclip = !drop;
            p.grounded = false;
            info!("script: rise to {:.2}{}", t.translation, if drop { ", dropped" } else { "" });
        }
        "givepower" => {
            // givepower <Blink|DarkVision|...|Vitality|...> [level]
            if let Some(name) = cmd.get(1) {
                let lvl = cmd.get(2).and_then(|v| v.parse().ok()).unwrap_or(1u8);
                stats.powers.insert(name.clone(), lvl);
                info!("script: power {name} level {lvl}");
            }
        }
        "giveitem" => {
            // giveitem KEY: an abstract item, as the scripts give one (`HereticBrand_AbsItm`)
            if let Some(k) = cmd.get(1) {
                if !stats.notes.contains(k) {
                    stats.notes.push(k.clone());
                }
                *stats.items.entry(k.clone()).or_default() += 1;
                info!("script: item {k}");
            }
        }
        "giveupgrade" => {
            // giveupgrade <Twk_Upgrade_*>: an upgrade bought from Piero (the mask's optics...)
            if let Some(name) = cmd.get(1) {
                if !stats.upgrades.contains(name) {
                    stats.upgrades.push(name.clone());
                }
                info!("script: upgrade {name}");
            }
        }
        "weapons" => {
            // weapons: Corvo's sword, pistol and crossbow (a map started on its own may lack them)
            stats.weapons = true;
        }
        "charms" => {
            // charms <n>: find n bone charms (the first of the list), wearing the first three
            let n: usize = cmd.get(1).and_then(|v| v.parse().ok()).unwrap_or(4);
            let names: Vec<String> = data.0.charms.iter().filter_map(|c| c.levels.first()).map(|l| l.0.clone()).take(n).collect();
            for (i, name) in names.into_iter().enumerate() {
                if i < 3 {
                    stats.charms.push(name.clone());
                }
                stats.charms_owned.push(name);
            }
        }
        "equipcharm" => {
            // equipcharm NAME: equip a particular cooked charm for regression runs.
            let name = cmd[1..].join(" ");
            if let Some(name) = data.0.charms.iter().flat_map(|c| &c.levels).map(|l| &l.0).find(|n| n.eq_ignore_ascii_case(&name)) {
                if !stats.charms_owned.contains(name) { stats.charms_owned.push(name.clone()); }
                if !stats.charms.contains(name) { stats.charms.push(name.clone()); }
                info!("script: equipped charm {name}");
            } else {
                warn!("script: unknown charm {name}");
            }
        }
        "chaos" => {
            // chaos N: the campaign's chaos level (the score at its step)
            let n: i32 = cmd.get(1).and_then(|v| v.parse().ok()).unwrap_or(0);
            stats.chaos_level = n;
            stats.chaos_score = data.0.darkness.levels.get(n.max(0) as usize).copied().unwrap_or(n * 12);
            if let Some(vm) = vm.as_mut() {
                vm.darkness = n;
                vm.darkness_score = stats.chaos_score;
            }
        }
        "kop" => {
            // kop OP [INPUT]: activate a level script op's input (testing a sequence's step)
            if let (Some(op), Some(vm)) = (cmd.get(1).and_then(|v| v.parse::<u32>().ok()), vm.as_mut()) {
                let input = cmd.get(2).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
                info!("script: activate op {op} input {input}");
                vm.activate_op(op, input);
            }
        }
        "remote" => {
            // remote EVENT: as the level scripts' SeqAct_ActivateRemoteEvent
            if let (Some(name), Some(vm)) = (cmd.get(1), vm.as_mut()) {
                info!("script: remote event {name}");
                vm.remote_event(name);
            }
        }
        "posteffect" => {
            // posteffect EFFECT [off]: as the level scripts' DisSeqAct_PostProcess (Epp_MaskOn...)
            if let (Some(name), Some(vm)) = (cmd.get(1), vm.as_mut()) {
                vm.post_effects.retain(|e| e != name);
                if cmd.get(2).map(String::as_str) != Some("off") {
                    vm.post_effects.push(name.clone());
                }
                info!("script: post effects {:?}", vm.post_effects);
            }
        }
        "fx" => {
            // fx <effect> [distance]: play an original gameplay effect in front of the view
            if let Some(name) = cmd.get(1) {
                let d = cmd.get(2).and_then(|v| v.parse::<f32>().ok()).unwrap_or(4.0);
                let fwd = Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, 0.0) * Vec3::NEG_Z;
                let at = t.translation + Vec3::Y * 0.6 + fwd * d;
                let name: &'static str = Box::leak(name.clone().into_boxed_str());
                fx.write(crate::particles::SpawnEffect::at(name, at));
                info!("script: fx {name} at {at:.1}");
            }
        }
        "select" => {
            // select <power or item>: hold it (`IncendiaryBolt`, `Grenade`, `Blink`, ...)
            if let Some(name) = cmd.get(1) {
                if let Some(pw) = crate::powers::SHORTCUT_ORDER.iter().copied().find(|p| format!("{p:?}").eq_ignore_ascii_case(name)) {
                    powers.selected = pw;
                    powers.aiming = false;
                    info!("script: select {pw:?}");
                }
            }
        }
        "flare" => {
            // flare [distance]: a steady gameplay light ahead (a burning flare's), until exit
            let d = cmd.get(1).and_then(|v| v.parse::<f32>().ok()).unwrap_or(2.0);
            let brightness = cmd.get(2).and_then(|v| v.parse::<f32>().ok()).unwrap_or(4.0);
            let fwd = Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, 0.0) * Vec3::NEG_Z;
            let at = t.translation + Vec3::Y * 0.6 + fwd * d;
            commands.spawn((
                crate::fxlight::FxLight { color: Vec3::new(1.0, 0.55, 0.2), brightness, radius: 6.0 },
                Transform::from_translation(at),
                DespawnOnExit(GameState::InGame),
            ));
            info!("script: flare at {at:.1}");
        }
        "explode" => {
            // explode [distance [damage]]: a grenade's blast in front of the view
            let d = cmd.get(1).and_then(|v| v.parse::<f32>().ok()).unwrap_or(5.0);
            let fwd = Quat::from_euler(EulerRot::YXZ, p.yaw, p.pitch, 0.0) * Vec3::NEG_Z;
            let at = t.translation + Vec3::Y * 0.3 + fwd * d;
            let damage = cmd.get(2).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
            explosions.write(crate::gadgets::Explosion { at, radius: 6.0, full: 2.0, damage, effect: "grenade", player: None, kind: crate::gameplay::HitKind::Explosion, silent: false });
            info!("script: explode at {at:.1}");
        }
        "chokedust" => {
            // (tests) chokedust [distance]: a chokedust cloud in front of the view
            let d = cmd.get(1).and_then(|v| v.parse::<f32>().ok()).unwrap_or(3.0);
            let fwd = Quat::from_euler(EulerRot::YXZ, p.yaw, 0.0, 0.0) * Vec3::NEG_Z;
            let at = t.translation + fwd * d;
            commands.queue(move |w: &mut World| {
                w.write_message(crate::gadgets::ChokeDust { at, radius: 3.0, secs: 3.0 });
            });
            info!("script: chokedust at {at:.1}");
        }
        "grenade" => {
            // grenade [fuse] [npc]: an enemy grenade in reach of the view, or at
            // its owner's feet to check non-player kill attribution.
            let fuse = cmd.get(1).and_then(|v| v.parse::<f32>().ok()).unwrap_or(3.0).max(0.0);
            let at_npc = cmd.get(2).is_some_and(|v| v == "npc");
            let at = t.translation;
            commands.queue(move |w: &mut World| {
                let mut npcs = w.query::<(Entity, &Npc, &Transform)>();
                let owner = npcs.iter(w).filter(|(_, n, _)| !n.is_down()).min_by(|a, b| a.2.translation.distance_squared(at).total_cmp(&b.2.translation.distance_squared(at))).map(|(e, _, t)| (e, t.translation));
                let Some((owner, feet)) = owner else { return };
                let mut camera = w.query_filtered::<&GlobalTransform, With<crate::player::PlayerCamera>>();
                let Some(camera) = camera.iter(w).next() else { return };
                let from = if at_npc { feet + Vec3::Y * 0.2 } else { camera.translation() + camera.forward().as_vec3() * 1.0 };
                w.write_message(crate::gadgets::NpcGrenade {
                    owner, from, vel: Vec3::ZERO, fuse: [fuse, 0.5],
                    blast: dhcook::format::TrapBlast { radius: 3.5, full: 3.0, player_radius: 6.0, player_full: 1.5, damage: [50.0; 4], danger: 3.5 * 3.0, ..default() },
                    target: from, danger: 0.0, look: default(),
                });
                info!("script: enemy grenade at {from:.2}, fuse {fuse}");
            });
        }
        "ring" => {
            // (tests) ring [off]: the nearest alarm bell set ringing (or silenced), as the scripts'
            // `DisSeqAct_AlarmBell`
            let on = cmd.get(1).is_none_or(|v| v != "off");
            let at = t.translation;
            commands.queue(move |w: &mut World| {
                let mut dev = w.resource_mut::<crate::security::Devices>();
                let near = dev.list.iter().enumerate().filter(|(_, d)| d.def.kind == "AlarmBell").min_by(|a, b| Vec3::from(a.1.def.position).distance(at).total_cmp(&Vec3::from(b.1.def.position).distance(at))).map(|(i, _)| i);
                if let Some(i) = near {
                    let sound = dev.ring(i, on);
                    info!("script: alarm bell {i} {}", if on { "rings" } else { "silenced" });
                    if let Some((ev, pos)) = sound {
                        w.write_message(crate::audio::PostEvent::named(&ev, Some(pos)));
                    }
                }
            });
        }
        "summon" => {
            // (tests) summon [D] [LEVEL]: one of Daud's assassins summoned D m (3) ahead on the
            // floor there, for no enemy
            let d = cmd.get(1).and_then(|v| v.parse::<f32>().ok()).unwrap_or(3.0);
            let level = cmd.get(2).and_then(|v| v.parse::<u8>().ok()).unwrap_or(1);
            let fwd = Quat::from_rotation_y(p.yaw) * Vec3::NEG_Z;
            let at = t.translation + fwd * d - Vec3::Y * (crate::player::STAND_HALF + crate::player::RADIUS);
            commands.queue(move |w: &mut World| {
                w.write_message(crate::summon::Summon { at, target: None, level });
            });
        }
        "lob" => {
            // (tests) lob [NAME]: the nearest standing character with grenades (whose name or pawn
            // holds NAME) lobs its own at Corvo, as its fight would
            let at = t.translation;
            let named = cmd.get(1).cloned().unwrap_or_default();
            commands.queue(move |w: &mut World| {
                let mut npcs = w.query::<(Entity, &Npc, &Transform)>();
                let thrower = npcs
                    .iter(w)
                    .filter(|(_, n, _)| !n.is_down() && !n.arms.grenades.is_empty() && (named.is_empty() || n.name.contains(&named) || n.pawn.contains(&named)))
                    .min_by(|a, b| a.2.translation.distance_squared(at).total_cmp(&b.2.translation.distance_squared(at)))
                    .map(|(e, n, t)| (e, n.arms.grenades[0].clone(), t.translation));
                let Some((owner, g, pos)) = thrower else { return };
                let toward = (at - pos).with_y(0.0).normalize_or_zero();
                let from = pos + Vec3::Y * 0.6 + toward * 0.5;
                let vel = crate::gadgets::aim_throw(from, at - Vec3::Y * 0.8, g.speed);
                w.write_message(crate::gadgets::NpcGrenade { owner, from, vel, fuse: g.fuse, blast: g.blast.clone(), target: at, danger: g.danger, look: g.look.clone() });
                info!("script: lob {} ({:?})", g.look.mesh, g.look.linger);
            });
        }
        "bottle" => {
            // (tests) bottle: the nearest thug with a whiskey bottle throws one at Corvo
            let at = t.translation;
            commands.queue(move |w: &mut World| {
                let mut npcs = w.query::<(Entity, &Npc, &Transform)>();
                let thug = npcs
                    .iter(w)
                    .filter(|(_, n, _)| !n.is_down() && n.arms.whiskey.is_some())
                    .min_by(|a, b| a.2.translation.distance_squared(at).total_cmp(&b.2.translation.distance_squared(at)))
                    .map(|(e, n, t)| (e, t.translation, n.arms.whiskey.clone().unwrap_or_default()));
                let Some((owner, pos, whiskey)) = thug else { return };
                let from = pos + Vec3::Y * 0.7 + (at - pos).with_y(0.0).normalize_or_zero() * 0.4;
                let vel = crate::gadgets::aim_throw(from, at - Vec3::Y * 0.8, whiskey.throw_speed);
                w.write_message(crate::whiskey::NpcBottle { owner, from, vel, blast: whiskey.blast });
                info!("script: a thug's bottle from {from:.2}");
            });
        }
        "rock" => {
            // (tests) rock: the nearest character with a throwing hand throws at Corvo
            let at = t.translation;
            commands.queue(move |w: &mut World| {
                let difficulty = w.get_resource::<crate::settings::Settings>().map_or(1, |s| s.difficulty);
                let mut npcs = w.query::<(Entity, &Npc, &Transform)>();
                let who = npcs
                    .iter(w)
                    .filter(|(_, n, _)| !n.is_down() && n.arms.throwing.is_some())
                    .min_by(|a, b| a.2.translation.distance_squared(at).total_cmp(&b.2.translation.distance_squared(at)))
                    .map(|(e, n, t)| (e, t.translation, n.arms.throwing.clone().unwrap_or_default()));
                let Some((owner, pos, th)) = who else { return };
                let from = pos + Vec3::Y * 0.8 + (at - pos).with_y(0.0).normalize_or_zero() * 0.3;
                let vel = crate::gadgets::aim_throw(from, at, th.speed);
                w.write_message(crate::thrown::NpcThrow { owner, from, vel, damage: th.damage[(difficulty as usize).min(3)] });
                info!("script: a thrown thing from {from:.2}");
            });
        }
        "rewire" => {
            // (tests) rewire: the nearest wall of light (or other device within 30 m) turned on
            // its owners, as its circuitry panel rewired
            // (the nearest wall by its face, else any device near)
            let wall = devices.list.iter().enumerate().filter_map(|(i, dv)| dv.wall_face().map(|w| (i, w.0.distance(t.translation)))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i);
            if let Some(i) = wall {
                devices.list[i].rewired = true;
            }
            let ok = wall.is_some() || devices.rewire_near("", t.translation).is_some();
            let which: Vec<String> = devices.list.iter().filter(|d| d.rewired).map(|d| format!("{} ({})", d.def.actor, d.def.kind)).collect();
            info!("script: rewire {}: {}", if ok { "done" } else { "found nothing" }, which.join(", "));
        }
        "wallnpc" => {
            // (tests) wallnpc: the nearest character the nearest wall of light would strike, put
            // in it
            let near = devices
                .list
                .iter()
                .filter_map(|dv| dv.wall_face().map(|w| (dv, w.0)))
                .min_by(|a, b| a.1.distance(t.translation).total_cmp(&b.1.distance(t.translation)));
            if let Some((dv, mid)) = near {
                let (friendly, rewired, actor) = (dv.def.friendly.clone(), dv.rewired, dv.def.actor.clone());
                commands.queue(move |w: &mut World| {
                    let mut q = w.query::<(Entity, &Npc, &Transform)>();
                    let pick = q
                        .iter(w)
                        .filter(|(_, n, _)| !n.is_down() && if rewired { n.enemy } else { !n.faction.is_empty() && !friendly.contains(&n.faction) })
                        .min_by(|a, b| a.2.translation.distance(mid).total_cmp(&b.2.translation.distance(mid)))
                        .map(|(e, n, _)| (e, n.faction.clone()));
                    if let Some((e, faction)) = pick {
                        if let Some(mut nt) = w.get_mut::<Transform>(e) {
                            nt.translation = mid;
                        }
                        info!("script: wallnpc {e:?} ({faction}) into {actor} at {mid:.1}");
                    } else {
                        info!("script: wallnpc: no one {actor} would strike");
                    }
                });
            }
        }
        "grab" => {
            // (tests) grab [NAME]: the nearest loose prop (its name holding NAME) in hand, as
            // picked up
            let want = cmd.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
            let at = t.translation;
            commands.queue(move |w: &mut World| {
                let mut q = w.query::<(Entity, &crate::props::Prop, &Transform)>();
                let all: Vec<(Entity, usize, Option<Entity>, Vec3)> = q.iter(w).map(|(e, p, pt)| (e, p.index, p.body().0, pt.translation)).collect();
                let Some(level) = w.get_resource::<crate::level::LevelInfo>() else { return };
                let pick = all
                    .iter()
                    .filter(|(_, i, b, _)| b.is_some() && level.scene.movables.get(*i).is_some_and(|m| !m.fixed && m.interactable && m.name.to_ascii_lowercase().contains(&want)))
                    .min_by(|a, b| a.3.distance(at).total_cmp(&b.3.distance(at)))
                    .map(|(e, i, b, _)| (*e, b.unwrap_or(*e), level.scene.movables[*i].name.clone()));
                if let Some((e, body, name)) = pick {
                    // (in hand at once: before the eyes)
                    let mut cam = w.query_filtered::<&GlobalTransform, With<crate::player::PlayerCamera>>();
                    if let Some(c) = cam.iter(w).next().copied() {
                        if let Some(mut bt) = w.get_mut::<Transform>(body) {
                            bt.translation = c.translation() + c.forward().as_vec3() * 1.0 - Vec3::Y * 0.15;
                        }
                    }
                    w.resource_mut::<crate::props::Held>().0 = Some(e);
                    w.entity_mut(body).insert(bevy_rapier3d::prelude::RigidBody::Dynamic);
                    if let Some(mut g) = w.get_mut::<bevy_rapier3d::prelude::GravityScale>(body) {
                        g.0 = 0.0;
                    }
                    info!("script: grab {name}");
                }
            });
        }
        "tankcharge" => {
            // tankcharge N: every whale oil tank's oil (charges) set to N
            let n = f(1);
            for c in devices.charges.values_mut() {
                *c = n;
            }
            info!("script: {} tanks at {n}", devices.charges.len());
        }
        "ammo" => {
            // ammo <type 0-7> [n]: the original ammo types (0 bullets .. 6 grenades, 7 sticky)
            let ty: u8 = cmd.get(1).and_then(|v| v.parse().ok()).unwrap_or(6);
            let n: u32 = cmd.get(2).and_then(|v| v.parse().ok()).unwrap_or(3);
            let (name, n) = crate::gadgets::give_ammo(&mut stats, &attrs, ty, n);
            info!("script: {name} +{n}");
        }
        "bolts" => {
            // (tests) bolts N: his quiver holds N
            stats.bolts = cmd.get(1).and_then(|v| v.parse().ok()).unwrap_or(0).min(attrs.bolt_capacity);
            info!("script: bolts {} of {}", stats.bolts, attrs.bolt_capacity);
        }
        "tutnote" => {
            // (tests) tutnote DTN_NAME: a tutorial note received, as a pickup hands it over
            if let Some(id) = cmd.get(1) {
                crate::tutorials::received(&mut stats, id);
                info!("script: tutnote {id}");
            }
        }
        "elixirs" => {
            // Set a test inventory to exercise full and partially full pickups.
            let mana = cmd.get(1).is_some_and(|s| s == "mana");
            let n = cmd.get(2).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0).min(attrs.elixir_capacity(mana));
            if mana { stats.mana_elixirs = n; } else { stats.health_elixirs = n; }
        }
        "inventory" => {
            // Exercise the same confiscation/return path as campaign Kismet.
            if let Some(vm) = vm.as_mut() {
                let put_away = cmd.get(1).is_some_and(|s| s == "stash");
                vm.inventory_ops.push(crate::kismet::InventoryOp { put_away, upgrades: true, keep: vec!["Twk_Inv_HeartCorvo".into(), "Rune_AbsItm".into()], keep_notes: true });
            }
        }
        "addobjective" => {
            // addobjective NAME: the objective whose path holds NAME added, its tasks to do (as
            // `DisSeqAct_AddObjective`)
            let name = cmd.get(1).cloned().unwrap_or_default().to_ascii_lowercase();
            commands.queue(move |w: &mut World| {
                if let Some(mut vm) = w.get_resource_mut::<crate::kismet::Vm>() {
                    let g = vm.g.clone();
                    if let Some(o) = g.objectives.iter().find(|o| o.path.to_ascii_lowercase().contains(&name)) {
                        if !vm.objectives.contains(&o.path) {
                            for t in &o.tasks {
                                vm.tasks.entry(t.path.clone()).or_insert((crate::kismet::TaskState::Active, t.hidden));
                            }
                            vm.objectives.push(o.path.clone());
                            vm.tasks.insert(o.path.clone(), (crate::kismet::TaskState::Active, false));
                            info!("script: objective {}", o.path);
                        }
                    }
                }
            });
        }
        "taskstate" => {
            // taskstate NAME done|failed|active: the objective or task whose path holds NAME set so
            // (the journal's history in tests)
            let name = cmd.get(1).cloned().unwrap_or_default().to_ascii_lowercase();
            let state = match cmd.get(2).map(String::as_str) {
                Some("done") => crate::kismet::TaskState::Completed,
                Some("failed") => crate::kismet::TaskState::Failed,
                _ => crate::kismet::TaskState::Active,
            };
            commands.queue(move |w: &mut World| {
                if let Some(mut vm) = w.get_resource_mut::<crate::kismet::Vm>() {
                    let key = vm.tasks.keys().filter(|k| k.to_ascii_lowercase().contains(&name)).min().cloned();
                    if let Some(k) = key {
                        info!("script: {k} -> {state:?}");
                        if let Some(t) = vm.tasks.get_mut(&k) {
                            t.0 = state;
                        }
                    }
                }
            });
        }
        "runes" => {
            stats.runes = cmd.get(1).and_then(|v| v.parse().ok()).unwrap_or(10);
        }
        "mana" => {
            stats.mana = cmd.get(1).and_then(|v| v.parse().ok()).unwrap_or(stats.max_mana);
            stats.mana_cap = stats.max_mana;
        }
        "givekey" => {
            // (tests) givekey NAME...: a key on his ring by the name doors know it by ("Lighthouse
            // Elevator Key")
            let name = cmd[1..].join(" ");
            if !name.is_empty() && !stats.keys.contains(&name) {
                info!("script: key {name} on the ring");
                stats.keys.push(name);
            }
        }
        "adrenaline" => {
            // adrenaline [N]: Blood Thirst's adrenaline (as the original's `PlayerFillAdrenaline`:
            // full, `Attribute_AdrenalineMax` 250 on every difficulty)
            stats.adrenaline = cmd.get(1).and_then(|v| v.parse().ok()).unwrap_or(250.0);
        }
        "tpnpc" | "tpbody" => {
            // stand `D` metres (default 2.5) in front of the nearest living hostile NPC (whose
            // name holds `NAME`, if given), facing it; `tpbody`: the nearest body
            let d = cmd.get(1).and_then(|s| s.parse::<f32>().ok()).unwrap_or(2.5);
            let filter = cmd.get(2).map(String::as_str).filter(|f| *f != "-").unwrap_or("");
            let pitch = cmd.get(3).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
            let near = npcs
                .iter()
                .filter(|(n, _, _)| if cmd[0] == "tpbody" { n.is_down() } else { (n.hostile() || !filter.is_empty()) && !n.is_down() })
                .filter(|(n, _, _)| n.name.contains(filter) || n.pawn.contains(filter))
                .min_by(|a, b| a.1.translation.distance(t.translation).total_cmp(&b.1.translation.distance(t.translation)));
            if let Some((n, nt, _)) = near {
                // in front if there's room, else the first open side
                let open = |dir: Vec3| {
                    use bevy_rapier3d::prelude::*;
                    let Ok(ctx) = rapier.single() else { return true };
                    let f = QueryFilter::default().groups(CollisionGroups::new(Group::ALL, crate::level::GROUP_WORLD));
                    let from = nt.translation + Vec3::Y * 0.5;
                    ctx.cast_ray(from, dir, d + 0.5, true, f).is_none() && ctx.cast_ray(from + dir * d, -Vec3::Y, 2.5, true, f).is_some()
                };
                let dir = (0..8).map(|i| Quat::from_rotation_y(i as f32 * std::f32::consts::FRAC_PI_4) * n.forward()).find(|&dir| open(dir)).unwrap_or(n.forward());
                let pos = nt.translation + dir * d + Vec3::Y * 0.3;
                let to = nt.translation - pos;
                t.translation = pos;
                p.yaw = (-to.x).atan2(-to.z);
                p.pitch = pitch;
                p.velocity = Vec3::ZERO;
                info!("script: tpnpc to {} near {} at {}", pos, n.name, nt.translation);
            }
        }
        "floors" => {
            // the navmesh's polygons with no floor for Corvo under their middle, or no room for
            // someone to stand there
            use bevy_rapier3d::prelude::*;
            if let (Some(level), Ok(ctx)) = (level.as_ref(), rapier.single()) {
                let nm = &level.scene.navmesh;
                let f = QueryFilter::default().exclude_sensors().groups(CollisionGroups::new(Group::ALL, crate::level::GROUP_WORLD));
                let body = Collider::capsule_y(0.5, 0.2);
                let (mut none, mut tight) = (Vec::new(), Vec::new());
                for q in nm.polys.iter().filter(|q| q.verts.len() > 2) {
                    let c = q.verts.iter().filter_map(|&i| nm.verts.get(i as usize)).map(|v| Vec3::from(*v)).sum::<Vec3>() / q.verts.len() as f32;
                    match ctx.cast_ray(c + Vec3::Y * 1.0, Vec3::NEG_Y, 2.2, true, f) {
                        None => none.push(c),
                        Some((_, d)) => {
                            let mut met = None;
                            ctx.intersect_shape(c + Vec3::Y * (1.0 - d + 1.15), Quat::IDENTITY, &*body.raw, f, |e| {
                                met = Some(e);
                                false
                            });
                            tight.extend(met.map(|e| (c, e)));
                        }
                    }
                }
                info!("script: floors: of {} polygons {} have none, {} no room", nm.polys.len(), none.len(), tight.len());
                for c in none.iter().take(12) {
                    info!("script: no floor at {c:.2}");
                }
                // (told by what is in the way, the commonest first)
                commands.queue(move |w: &mut World| {
                    use std::collections::HashMap;
                    let mut own: HashMap<Entity, u32> = HashMap::new();
                    for (li, c) in w.query::<(&crate::level::LevelInstance, &crate::level::InstanceCollider)>().iter(w) {
                        own.insert(c.0, li.index);
                    }
                    let Some(level) = w.get_resource::<crate::level::LevelInfo>() else { return };
                    let mut by: HashMap<String, Vec<Vec3>> = HashMap::new();
                    for (c, e) in tight {
                        let i = own.get(&e).and_then(|i| level.scene.instances.get(*i as usize));
                        let name = i.map(|i| format!("{} {}", i.class, level.scene.meshes.get(i.mesh as usize).map(|m| m.name.as_str()).unwrap_or("?"))).unwrap_or_else(|| "(no instance)".into());
                        by.entry(name).or_default().push(c);
                    }
                    let mut by: Vec<_> = by.into_iter().collect();
                    by.sort_by_key(|b| std::cmp::Reverse(b.1.len()));
                    for (name, at) in by.iter().take(12) {
                        info!("script: no room: {} for {name}, at {:.2}", at.len(), at[0]);
                    }
                });
            }
        }
        "card" => {
            // card KIND NAME PORTRAIT: the HUD's target card (tests; 0 assassinated .. 3 spared)
            let kind = cmd.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
            let fate = crate::targetcard::Fate { name: cmd.get(2).cloned().unwrap_or_default().replace('_', " "), portrait: cmd.get(3).cloned().unwrap_or_default(), kind };
            commands.queue(move |w: &mut World| {
                if let Some(mut q) = w.get_resource_mut::<crate::objnotify::ObjectiveQueue>() {
                    q.push_target(fate);
                }
            });
        }
        "objpopup" => {
            // objpopup added|updated|completed|failed NAME|TASK|TASK (tests; `_` for spaces, a
            // task's state after `:`)
            use crate::objnotify::ObjState;
            let st = |s: &str| match s {
                "completed" => ObjState::Completed,
                "failed" => ObjState::Failed,
                "updated" => ObjState::Updated,
                _ => ObjState::Added,
            };
            let state = st(cmd.get(1).map(String::as_str).unwrap_or("added"));
            let rest = cmd[2.min(cmd.len())..].join(" ").replace('_', " ");
            let mut parts = rest.split('|');
            let name = parts.next().unwrap_or("").to_string();
            let tasks = parts.map(|t| t.split_once(':').map(|(a, b)| (a.to_string(), st(b))).unwrap_or((t.to_string(), ObjState::Added))).collect();
            commands.queue(move |w: &mut World| {
                if let Some(mut q) = w.get_resource_mut::<crate::objnotify::ObjectiveQueue>() {
                    q.push(crate::objnotify::ObjectiveNotice { name, state, tasks });
                }
            });
        }
        "pointer" => {
            // (tests) pointer X Y: the pointer over the window at X, Y (logical pixels) for a
            // choice's options; pointer off: none
            let at = (cmd.get(1).map(String::as_str) != Some("off")).then(|| Vec2::new(f(1), f(2)));
            commands.queue(move |w: &mut World| {
                if let Some(mut p) = w.get_resource_mut::<crate::choice::ChoicePointer>() {
                    p.0 = at;
                }
            });
        }
        "click" => {
            // (tests) click: the left button pressed and let go
            script.held.push((Input::Mouse(MouseButton::Left), 0.05));
        }
        "choice" => {
            // choice A|B|C: a choice put to Corvo (tests; `_` for spaces; `DH_CHOICE=show`
            // leaves it up)
            let opts: Vec<(usize, String)> = cmd[1..].join(" ").replace('_', " ").split('|').enumerate().map(|(i, t)| (i, t.to_string())).collect();
            commands.queue(move |w: &mut World| {
                if let Some(mut c) = w.get_resource_mut::<crate::choice::Choice>() {
                    c.ask(u32::MAX, opts, String::new());
                }
            });
        }
        "breath" => {
            // breath N: seconds of breath left (tests: the oxygen gauge, as it fills back)
            let b = f(1);
            commands.queue(move |w: &mut World| {
                if let Some(mut s) = w.get_resource_mut::<crate::swim::Swim>() {
                    s.breath = b.clamp(0.0, s.max);
                }
            });
        }
        "tutwindow" => {
            // tutwindow IMG TEXT: the tutorial window (0 gear, 1 note, 2 rune, 3 charm; `_` for
            // spaces, `|` for new lines)
            let img = cmd.get(1).and_then(|s| s.parse().ok()).unwrap_or(2);
            let text = cmd.get(2..).map(|w| w.join(" ")).unwrap_or_default().replace('_', " ").replace('|', "\n");
            commands.queue(move |w: &mut World| w.resource_mut::<crate::tutwindow::TutorialWindow>().push(text, img));
        }
        "message" | "tutorial" => {
            // message TEXT / tutorial TEXT: a HUD game message or tutorial (tests; `_` for
            // spaces)
            let text = cmd[1..].join(" ").replace('_', " ");
            let tutorial = cmd[0] == "tutorial";
            commands.queue(move |w: &mut World| {
                if let Some(mut m) = w.get_resource_mut::<crate::gameplay::HudMessages>() {
                    if tutorial {
                        m.tutorial(text, 10.0);
                    } else {
                        m.push(text);
                    }
                }
            });
        }
        "pawntext" => {
            // pawntext KEY: one of Corvo's pawn strings as a tutorial, as the trackers would say
            // it (tests: the PC's or, a pad in use, the console's words)
            let key = cmd.get(1).cloned().unwrap_or_default();
            commands.queue(move |w: &mut World| {
                let t = w.resource::<crate::gamedata::Data>().pawn_text(&key, "");
                info!("script: pawntext {key}: {t:?}");
                if let Some(mut m) = w.get_resource_mut::<crate::gameplay::HudMessages>() {
                    m.tutorial(t, 10.0);
                }
            });
        }
        "location" => {
            // location NAME: the location banner (tests)
            let name = cmd[1..].join(" ").replace('_', " ");
            commands.queue(move |w: &mut World| {
                if let Some(mut ui) = w.get_resource_mut::<crate::kismet::ScriptUi>() {
                    ui.location = Some((name, false));
                }
            });
        }
        "notarget" => {
            // notarget [0]: the characters stop seeing Corvo (0: they see him again)
            if cmd.get(1).is_some_and(|s| s == "0") {
                commands.remove_resource::<NoTarget>();
            } else {
                commands.insert_resource(NoTarget);
            }
        }
        "aware" => {
            // aware 1,2,3,4,0: the awareness markers step through these levels (tests)
            let levels = cmd.get(1).map(|l| l.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
            commands.insert_resource(crate::awareness::ForcedLevels { levels, t0: None });
        }
        "calm" => {
            // (tests) calm: the nearest living hostile character settles down, unaware again
            if let Some((e, _, _)) = npc_ents.iter().filter(|(_, n, _)| n.hostile() && !n.is_down()).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                commands.queue(move |w: &mut World| {
                    if let Some(mut n) = w.get_mut::<Npc>(e) {
                        n.alert = crate::npc::Alert::Unaware;
                        n.set_mode(crate::npc::Mode::Return);
                        info!("script: calm {}", n.name);
                    }
                });
            }
        }
        "heed" => {
            // (tests) heed [NAME] [BEHIND]: the nearest standing hostile character (whose name or
            // pawn holds NAME) head-tracks a spot BEHIND metres (default 3) behind it, its
            // attention at that level, as if it had heard something there
            let named = cmd.get(1).cloned().unwrap_or_default();
            let behind = cmd.get(2).and_then(|s| s.parse::<f32>().ok()).unwrap_or(3.0);
            if let Some((e, _, nt)) = npc_ents.iter().filter(|(_, n, _)| n.hostile() && !n.is_down() && (named.is_empty() || n.name.contains(&named) || n.pawn.contains(&named))).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                let from = nt.translation;
                commands.queue(move |w: &mut World| {
                    if let Some(mut n) = w.get_mut::<Npc>(e) {
                        n.awareness = 0.3;
                        n.attn_level = 1;
                        n.last_seen = Some(from - n.forward() * behind);
                        info!("script: heed {} ({behind} m behind)", n.name);
                    }
                });
            }
        }
        "befriend" => {
            // (tests) befriend [NAME]: the nearest standing character (whose name or pawn holds
            // NAME) is no enemy of Corvo's, as a script's disposition makes it, unaware again
            let named = cmd.get(1).cloned().unwrap_or_default();
            if let Some((e, _, _)) = npc_ents.iter().filter(|(_, n, _)| !n.is_down() && (named.is_empty() || n.name.contains(&named) || n.pawn.contains(&named))).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                commands.queue(move |w: &mut World| {
                    if let Some(mut n) = w.get_mut::<Npc>(e) {
                        n.enemy = false;
                        n.alert = crate::npc::Alert::Unaware;
                        n.awareness = 0.0;
                        info!("script: befriend {}", n.name);
                    }
                });
            }
        }
        "lookhere" => {
            // (tests) lookhere [NAME]: the nearest standing character (whose name or pawn holds
            // NAME) watches Corvo, whatever its attention
            let named = cmd.get(1).cloned().unwrap_or_default();
            if let Some((e, n, _)) = npc_ents.iter().filter(|(_, n, _)| !n.is_down() && (named.is_empty() || n.name.contains(&named) || n.pawn.contains(&named))).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                commands.entity(e).try_insert(crate::npc::ForceLook);
                info!("script: lookhere {}", n.name);
            }
        }
        "faceme" => {
            // (tests) faceme [NAME]: the nearest standing character (whose name or pawn holds NAME)
            // turned to face Corvo, and kept so where it stands
            let named = cmd.get(1).cloned().unwrap_or_default();
            if let Some((e, _, nt)) = npc_ents.iter().filter(|(_, n, _)| !n.is_down() && (named.is_empty() || n.name.contains(&named) || n.pawn.contains(&named))).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                let to = (t.translation - nt.translation).with_y(0.0);
                let yaw = (-to.x).atan2(-to.z);
                commands.queue(move |w: &mut World| {
                    if let Some(mut n) = w.get_mut::<Npc>(e) {
                        n.yaw = yaw;
                        n.home_yaw = yaw;
                    }
                });
            }
        }
        "lose" => {
            // (tests) lose [NAME]: the nearest character fighting Corvo (whose name holds NAME)
            // loses him, searching where it saw him last (as its brain does)
            let named = cmd.get(1).cloned().unwrap_or_default();
            let at = t.translation;
            if let Some((e, _, _)) = npc_ents.iter().filter(|(_, n, _)| !n.is_down() && n.mode == crate::npc::Mode::Combat && (named.is_empty() || n.name.contains(&named))).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                commands.queue(move |w: &mut World| {
                    if let Some(mut n) = w.get_mut::<Npc>(e) {
                        n.set_mode(crate::npc::Mode::Search);
                        n.last_seen = Some(at);
                        info!("script: lose {}", n.name);
                    }
                });
            }
        }
        "strike" => {
            // (tests) strike D [NAME]: the nearest living character (whose name or pawn holds NAME)
            // takes a blow of Corvo's sword of D damage
            let (dmg, named) = (f(1), cmd.get(2).cloned().unwrap_or_default());
            if let Some((e, _, _)) = npc_ents.iter().filter(|(_, n, _)| !n.is_down() && (named.is_empty() || n.name.contains(&named) || n.pawn.contains(&named))).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                let from = t.translation;
                commands.queue(move |w: &mut World| {
                    w.write_message(crate::gameplay::NpcHit { npc: e, damage: dmg, kind: crate::gameplay::HitKind::Sword, from });
                });
            }
        }
        "npcclip" => {
            // (tests) npcclip CLIP [NAME]: the nearest standing character (whose name or pawn holds
            // NAME) plays CLIP once, as a finisher's is played on it
            let (clip, named) = (cmd.get(1).cloned().unwrap_or_default(), cmd.get(2).cloned().unwrap_or_default());
            if let Some((e, _, _)) = npc_ents.iter().filter(|(_, n, _)| !n.is_down() && (named.is_empty() || n.name.contains(&named) || n.pawn.contains(&named))).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                info!("script: npcclip {clip}");
                // (a killing clip, `_Slave`: it dies playing it, as a finisher's victim)
                if clip.ends_with("_Slave") {
                    let from = t.translation;
                    commands.entity(e).try_insert(crate::npc::AssassinClip(clip));
                    commands.queue(move |w: &mut World| {
                        w.write_message(crate::gameplay::NpcHit { npc: e, damage: 999.0, kind: crate::gameplay::HitKind::Assassinate, from });
                    });
                } else {
                    commands.entity(e).try_insert(crate::npc::FinisherClip(clip, false));
                }
            }
        }
        "burn" => {
            // (tests) burn [NAME]: the nearest living character (whose name or pawn holds NAME) set
            // on fire, as an incendiary bolt does
            let named = cmd.get(1).cloned().unwrap_or_default();
            if let Some((e, _, _)) = npc_ents.iter().filter(|(_, n, _)| !n.is_down() && (named.is_empty() || n.name.contains(&named) || n.pawn.contains(&named))).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                let from = t.translation;
                commands.queue(move |w: &mut World| {
                    w.write_message(crate::gameplay::NpcHit { npc: e, damage: 100.0, kind: crate::gameplay::HitKind::Fire, from });
                });
            }
        }
        "stun" => {
            // (tests) stun S [NAME]: the nearest living character (whose name holds NAME) staggered
            // S seconds, as Corvo's parry leaves it
            let (secs, named) = (f(1), cmd.get(2).cloned().unwrap_or_default());
            if let Some((e, _, _)) = npc_ents.iter().filter(|(_, n, _)| !n.is_down() && (named.is_empty() || n.name.contains(&named))).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                commands.queue(move |w: &mut World| {
                    if let Some(mut n) = w.get_mut::<Npc>(e) {
                        n.stagger = secs;
                        n.attack_t = None;
                        n.swing = None;
                        info!("script: stun {} {secs} s", n.name);
                    }
                });
            }
        }
        "flinch" => {
            // (tests) flinch [NAME]: the nearest living character (whose name holds NAME) takes
            // a weak hit from ahead, its additive flinch laid over what it does
            let named = cmd.get(1).cloned().unwrap_or_default();
            if let Some((e, _, _)) = npc_ents.iter().filter(|(_, n, _)| !n.is_down() && (named.is_empty() || n.name.contains(&named))).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                commands.queue(move |w: &mut World| {
                    if let Some(mut n) = w.get_mut::<Npc>(e) {
                        n.weak_hit = Some(0);
                        info!("script: flinch {}", n.name);
                    }
                });
            }
        }
        "rouse" => {
            // (tests) rouse [NAME [N]]: the nearest living hostile character (whose name holds
            // NAME; the N nearest) turns on Corvo, knowing where he is
            let named = cmd.get(1).cloned().unwrap_or_default();
            let count = cmd.get(2).and_then(|s| s.parse::<usize>().ok()).unwrap_or(1);
            let at = t.translation;
            let mut near: Vec<_> = npc_ents.iter().filter(|(_, n, _)| n.hostile() && !n.is_down() && (named.is_empty() || n.name.contains(&named))).collect();
            near.sort_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation)));
            for (e, _, _) in near.into_iter().take(count) {
                commands.queue(move |w: &mut World| {
                    if let Some(mut n) = w.get_mut::<Npc>(e) {
                        n.alert = crate::npc::Alert::Combat;
                        n.awareness = 1.0;
                        n.last_seen = Some(at);
                        n.set_mode(crate::npc::Mode::Combat);
                        info!("script: rouse {}", n.name);
                    }
                });
            }
        }
        "npcidle" => {
            // (tests) npcidle [NAME]: the nearest living hostile character (whose name holds NAME)
            // stops where it is, facing Corvo
            let named = cmd.get(1).cloned().unwrap_or_default();
            if let Some((e, _, nt)) = npc_ents.iter().filter(|(_, n, _)| n.hostile() && !n.is_down() && (named.is_empty() || n.name.contains(&named))).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                let to = t.translation - nt.translation;
                let yaw = (-to.x).atan2(-to.z);
                let home = nt.translation;
                commands.queue(move |w: &mut World| {
                    if let Some(mut n) = w.get_mut::<Npc>(e) {
                        n.patrol = Default::default();
                        n.home = home;
                        n.home_yaw = yaw;
                        n.yaw = yaw;
                        n.target = None;
                        n.set_mode(crate::npc::Mode::Idle);
                    }
                });
            }
        }
        "stream" => {
            // (tests) stream NAME [out]: a streamed sublevel loads (or goes)
            let name = cmd.get(1).cloned().unwrap_or_default();
            let out = cmd.get(2).is_some_and(|s| s == "out");
            if let Some(vm) = vm.as_mut() {
                if out {
                    vm.unload_level(&name);
                } else {
                    vm.load_level(&name);
                }
            }
        }
        "npchere" => {
            // (tests) npchere [D] [NAME]: the nearest standing hostile character (or, named, any
            // whose name holds NAME) is moved D m (default 1.5) before Corvo, on his floor
            let d = if cmd.len() > 1 { f(1) } else { 1.5 };
            let named = cmd.get(2).cloned().unwrap_or_default();
            let fwd = Quat::from_rotation_y(p.yaw) * Vec3::NEG_Z;
            let feet = t.translation - Vec3::Y * (crate::player::STAND_HALF + crate::player::RADIUS);
            let to = feet + fwd.with_y(0.0).normalize_or_zero() * d + Vec3::Y * (crate::npc::NPC_HALF + crate::npc::NPC_RADIUS);
            let at = t.translation;
            commands.queue(move |w: &mut World| {
                let mut q = w.query::<(&Npc, &mut Transform)>();
                if let Some((n, mut nt)) = q.iter_mut(w).filter(|(n, _)| !n.is_down() && (n.hostile() || !named.is_empty()) && (n.name.contains(&named) || n.pawn.contains(&named))).min_by(|a, b| a.1.translation.distance(at).total_cmp(&b.1.translation.distance(at))) {
                    info!("script: {} moved to {to:.2}", n.name);
                    nt.translation = to;
                }
            });
        }
        "launch" => {
            // (tests) launch VY [NAME]: the nearest living character (whose name holds NAME)
            // knocked off its feet, flung up at VY m/s (a fall from its height)
            let vy = f(1);
            let named = cmd.get(2).cloned().unwrap_or_default();
            let at = t.translation;
            commands.queue(move |w: &mut World| {
                let mut q = w.query::<(Entity, &mut Npc, &Transform)>();
                if let Some((e, mut n, _)) = q.iter_mut(w).filter(|(_, n, _)| n.mode != crate::npc::Mode::Dead && (n.name.contains(&named) || n.pawn.contains(&named))).min_by(|a, b| a.2.translation.distance(at).total_cmp(&b.2.translation.distance(at))) {
                    info!("script: {} launched at {vy} m/s", n.name);
                    n.floored = !n.is_down();
                    // (a body lying still: stirred again)
                    w.entity_mut(e).remove::<crate::ragdoll::Ragdoll>().insert(crate::ragdoll::GoLimp::now(Vec3::Y * vy, None));
                }
            });
        }        "tentacle" => {
            // (tests) tentacle [REACH]: a witch's tentacle called up at the spot nearest Corvo
            let at = t.translation;
            let reach = if cmd.len() > 1 { f(1) } else { 12.0 };
            commands.queue(move |w: &mut World| {
                w.write_message(crate::tentacle::SummonTentacle { witch: Entity::PLACEHOLDER, witch_at: at, near: at, reach });
            });
        }
        "alert" => {
            // (tests) alert [NAME]: the nearest standing characters (whose name or pawn holds
            // NAME) within 30 m know where Corvo is and fight
            let at = t.translation;
            let named = cmd.get(1).cloned().unwrap_or_default();
            commands.queue(move |w: &mut World| {
                let mut q = w.query::<(&mut Npc, &Transform)>();
                for (mut n, nt) in q.iter_mut(w) {
                    if n.is_down() || !(n.name.contains(&named) || n.pawn.contains(&named)) || nt.translation.distance(at) > 30.0 {
                        continue;
                    }
                    n.alert = crate::npc::Alert::Combat;
                    n.awareness = 1.0;
                    n.last_seen = Some(at);
                    n.set_mode(crate::npc::Mode::Combat);
                    info!("script: {} alerted", n.name);
                }
            });
        }
        "knockout" => {
            // (tests) knockout [NAME]: the nearest standing character (whose name or pawn holds
            // NAME) asleep where it stands
            let at = t.translation;
            let named = cmd.get(1).cloned().unwrap_or_default();
            commands.queue(move |w: &mut World| {
                let mut q = w.query::<(&mut Npc, &Transform)>();
                if let Some((mut n, _)) = q.iter_mut(w).filter(|(n, _)| !n.is_down() && (n.name.contains(&named) || n.pawn.contains(&named))).min_by(|a, b| a.1.translation.distance(at).total_cmp(&b.1.translation.distance(at))) {
                    info!("script: {} ({}) knocked out", n.name, n.pawn);
                    n.set_mode(crate::npc::Mode::Unconscious);
                }
            });
        }
        "distract" => {
            // (tests) distract WHAT [NAME|-] [side]: the nearest distractor whose scene has a group
            // (`cigarette`) or a clip (`Railing_Back`) of this name takes the nearest calm
            // character (whose name or pawn holds NAME), stood beside it, and Corvo two metres off
            // before it, or to its side, watching
            let at = t.translation;
            let group = cmd.get(1).cloned().unwrap_or_default().to_ascii_lowercase();
            let named = cmd.get(2).cloned().filter(|n| n != "-").unwrap_or_default();
            let side = cmd.get(3).is_some_and(|s| s == "side");
            commands.queue(move |w: &mut World| {
                let Some(scene) = w.get_resource::<crate::level::LevelInfo>().map(|l| l.scene.clone()) else { return };
                let holds = |d: &dhcook::format::Distractor| d.matinee.and_then(|m| scene.kismet.matinees.get(m as usize)).is_some_and(|m| m.groups.iter().any(|g| g.name.to_ascii_lowercase().contains(&group) || g.tracks.iter().any(|t| matches!(t, dhcook::format::KTrack::Anim(k) if k.iter().any(|k| k.1.to_ascii_lowercase().contains(&group))))));
                let near = |p: [f32; 3]| Vec3::from(p).distance(at);
                let Some((di, d)) = scene.distractors.iter().enumerate().filter(|(_, d)| holds(d)).min_by(|a, b| near(a.1.position).total_cmp(&near(b.1.position))) else {
                    info!("script: no distractor with a {group}");
                    return;
                };
                let spot = Vec3::from(d.position);
                let mut q = w.query::<(&Npc, &mut Transform)>();
                let Some((n, mut nt)) = q.iter_mut(w).filter(|(n, _)| !n.is_down() && (n.name.contains(&named) || n.pawn.contains(&named))).min_by(|a, b| a.1.translation.distance(spot).total_cmp(&b.1.translation.distance(spot))) else { return };
                nt.translation = spot + Vec3::Y * crate::npc::NPC_CENTER;
                let (spawner, name) = (n.spawner, n.name.clone());
                info!("script: {name} to {} at {spot:.1}, yaw {:.2}", d.name, d.yaw);
                w.resource_mut::<crate::distraction::ScriptDistractions>().0.push((spawner, di));
                let yaw = d.yaw - if side { std::f32::consts::FRAC_PI_2 } else { 0.0 };
                let ahead = Quat::from_rotation_y(yaw) * Vec3::NEG_Z;
                let mut q = w.query::<(&mut Player, &mut Transform)>();
                for (mut p, mut pt) in q.iter_mut(w) {
                    pt.translation = spot + ahead * 2.4 + Vec3::Y * 1.0;
                    p.yaw = yaw + std::f32::consts::PI;
                    p.pitch = 0.0;
                    p.velocity = Vec3::ZERO;
                }
            });
        }
        "slay" => {
            // (tests) slay [NAME]: the nearest standing character (whose name or pawn holds NAME;
            // `NAME$`: whose pawn ends with it) run through by Corvo's blade, wherever it is (its
            // death as any other: the scripts told, the statistics kept)
            let at = t.translation;
            let named = cmd.get(1).cloned().unwrap_or_default();
            commands.queue(move |w: &mut World| {
                let fits = |n: &Npc| match named.strip_suffix('$') {
                    Some(end) => n.pawn.ends_with(end),
                    None => n.name.contains(&named) || n.pawn.contains(&named),
                };
                let mut q = w.query::<(Entity, &Npc, &Transform)>();
                let found = q.iter(w).filter(|(_, n, _)| !n.is_down() && fits(n)).min_by(|a, b| a.2.translation.distance(at).total_cmp(&b.2.translation.distance(at))).map(|(e, n, nt)| (e, n.pawn.clone(), nt.translation));
                if let Some((e, pawn, nt)) = found {
                    info!("script: {pawn} slain at {nt:.1}");
                    w.write_message(crate::gameplay::NpcHit { npc: e, damage: 9999.0, kind: crate::gameplay::HitKind::Sword, from: nt + Vec3::Z });
                }
            });
        }
        "pistol" | "bow" => {
            // (tests) pistol [NAME]: the nearest standing hostile character (whose name holds NAME)
            // carries a pistol (or a tallboy's bow), and fights (knowing where Corvo is)
            let at = t.translation;
            let named = cmd.get(1).cloned().unwrap_or_default();
            let kind = if cmd[0] == "bow" { 2 } else { 1 };
            commands.queue(move |w: &mut World| {
                let mut q = w.query::<(&mut Npc, &Transform)>();
                if let Some((mut n, _)) = q.iter_mut(w).filter(|(n, _)| !n.is_down() && n.hostile() && n.name.contains(&named)).min_by(|a, b| a.1.translation.distance(at).total_cmp(&b.1.translation.distance(at))) {
                    // (and turns on Corvo)
                    n.ranged = kind;
                    n.enemy = true;
                    n.alert = crate::npc::Alert::Combat;
                    n.set_mode(crate::npc::Mode::Combat);
                    n.last_seen = Some(at);
                    info!("script: {} carries a pistol (may shoot {}, flags {:#x})", n.name, n.may_shoot(), n.brain_flags);
                }
            });
        }
        "spawn" => {
            // (tests) spawn NAME: a spawner the level scripts would start (a wolfhound's kennel)
            let want = cmd.get(1).cloned().unwrap_or_default();
            if let Some(i) = level.as_ref().and_then(|l| l.scene.spawners.iter().position(|sp| sp.name == want)) {
                commands.queue(move |w: &mut World| {
                    w.write_message(crate::npc::SpawnRequest::of(i as u32));
                });
                info!("script: spawn {want} (#{i})");
            }
        }
        "flash" => {
            // (tests) flash MOVIE SYMBOL [X Y]: a Scaleform symbol of the original movies on
            // the screen, at stage X Y (1280x720, scaled to the window), over everything
            if let (Some(movie), Some(sym)) = (cmd.get(1).cloned(), cmd.get(2).cloned()) {
                let at = Vec2::new(if cmd.len() > 3 { f(3) } else { 0.0 }, if cmd.len() > 4 { f(4) } else { 0.0 });
                commands.queue(move |w: &mut World| {
                    let tl = w.resource_mut::<crate::flash::MovieTimelines>().get(&movie);
                    let Some(tl) = tl else { return };
                    let Some(clip) = crate::flash::Clip::export(&tl, &sym) else {
                        warn!("script: no symbol {sym} in {movie}");
                        return;
                    };
                    let (ww, wh) = w.query_filtered::<&Window, With<bevy::window::PrimaryWindow>>().iter(w).next().map(|w| (w.width(), w.height())).unwrap_or((1280.0, 720.0));
                    let s = (ww / 1280.0).min(wh / 720.0);
                    let off = (Vec2::new(ww, wh) - Vec2::new(1280.0, 720.0) * s) * 0.5;
                    let mut fc = crate::flash::FlashClip::new(&movie, tl.clone(), clip);
                    fc.scale = s;
                    let p = off + at * s;
                    w.spawn((fc, Node { position_type: PositionType::Absolute, left: Val::Px(p.x), top: Val::Px(p.y), ..default() }, GlobalZIndex(100), Pickable::IGNORE, DespawnOnExit(crate::GameState::InGame)));
                    info!("script: flash {movie} {sym}");
                });
            }
        }
        "tpactor" => {
            // tpactor NAME [D]: stand D m (default 1.5) before a level-script actor, facing it
            let want = cmd.get(1).cloned().unwrap_or_default();
            let dist = if cmd.len() > 2 { f(2) } else { 1.5 };
            if let Some(a) = level.as_ref().and_then(|l| l.scene.kismet.actors.iter().find(|a| a.name == want)) {
                let at = Vec3::from(a.position);
                let fwd = Quat::from_rotation_y(a.yaw) * Vec3::NEG_Z;
                t.translation = at + fwd * dist + Vec3::Y * 0.9;
                let to = at + Vec3::Y * 1.0 - (t.translation + Vec3::Y * 0.7);
                p.yaw = (-to.x).atan2(-to.z);
                p.pitch = (to.y / to.length().max(1e-3)).asin();
                p.velocity = Vec3::ZERO;
                info!("script: tpactor {want} at {at:.1}");
            }
        }
        "ambush" => {
            // (tests) ambush [NAME]: the nearest living swordsman (whose name or pawn holds NAME)
            // turns on Corvo and lies in wait for him where it stands
            let named = cmd.get(1).cloned().unwrap_or_default();
            if let Some((e, _, _)) = npc_ents.iter().filter(|(_, n, _)| !n.is_down() && n.has_sword && (named.is_empty() || n.name.contains(&named) || n.pawn.contains(&named))).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                commands.queue(move |w: &mut World| {
                    if let Some(mut n) = w.get_mut::<Npc>(e) {
                        n.enemy = true;
                        n.alert = crate::npc::Alert::Combat;
                        n.set_mode(crate::npc::Mode::Combat);
                        n.ambush = Some(0.0);
                        n.gesture(9);
                    }
                });
            }
        }
        "whalerpull" => {
            // (tests) whalerpull S: the nearest whaler's Attract Spell pulls Corvo for S seconds
            let secs = f(1).max(0.5);
            let at = t.translation;
            commands.queue(move |w: &mut World| {
                let mut q = w.query::<(&mut crate::assassin::Whaler, &Transform)>();
                if let Some((mut wh, _)) = q.iter_mut(w).min_by(|a, b| a.1.translation.distance(at).total_cmp(&b.1.translation.distance(at))) {
                    wh.force_pull(secs);
                    info!("script: whaler pulls for {secs} s");
                }
            });
        }
        "lock" => {
            // (tests) lock N: the blades locked with the nearest standing hostile swordsman, N
            // presses already in
            let n = f(1) as u32;
            if let Some((e, _, _)) = npc_ents.iter().filter(|(_, n, _)| n.hostile() && !n.is_down() && n.has_sword).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                commands.queue(move |w: &mut World| {
                    if let Some(mut npc) = w.get_mut::<Npc>(e) {
                        npc.versus = true;
                        npc.attack_t = None;
                        npc.swing = None;
                        npc.gesture(4);
                    }
                    let mut v = w.resource_mut::<crate::combat::Versus>();
                    v.npc = Some(e);
                    v.t = 0.0;
                    v.presses = n;
                    v.seq += 1;
                });
            }
        }
        "clash" => {
            // (tests) the nearest living hostile swordsman's blow comes as Corvo strikes: it
            // faces him mid-swing (its blow due as his lands), and he attacks — a sword lock
            if let Some((e, _, nt)) = npc_ents.iter().filter(|(_, n, _)| n.hostile() && !n.is_down() && n.has_sword).min_by(|a, b| a.2.translation.distance(t.translation).total_cmp(&b.2.translation.distance(t.translation))) {
                let to = t.translation - nt.translation;
                let yaw = (-to.x).atan2(-to.z);
                commands.queue(move |w: &mut World| {
                    if let Some(mut n) = w.get_mut::<Npc>(e) {
                        n.alert = crate::npc::Alert::Combat;
                        n.set_mode(crate::npc::Mode::Combat);
                        n.sees_player = true;
                        n.stagger = 0.0;
                        n.yaw = yaw;
                        n.swing = Some(crate::npc::Swing { kind: crate::npc::MoveKind::Short, big: false, len: 0.85, hit: 0.4, reach: 2.6, lunge: 0.0, no_versus: false, more: Vec::new() });
                        // (its Short blow lands 0.83 s in, by its clip's zone; Corvo's 0.29 s after                        // his press)                        n.attack_t = Some(0.83 - 0.29);
                    }
                });
                script.held.push((Input::Mouse(MouseButton::Left), 0.05));
            }
        }
        "note" => {
            // note KEY: read a note (an abstract item's key, or `map:DUM_...`)
            if let Some(key) = cmd.get(1).cloned() {
                commands.queue(move |w: &mut World| {
                    w.write_message(crate::journal::ReadNote(key));
                });
            }
        }
        "store" => {
            // store TWEAK: open a store (`Twk_Store_Craftsman`, `Twk_Store_GriffShop`)
            if let Some(tweak) = cmd.get(1).cloned() {
                commands.queue(move |w: &mut World| {
                    w.write_message(crate::store::OpenStore(tweak, None));
                });
            }
        }
        "replay" => {
            // replay: the statistics' Replay Mission pressed (asked first)
            commands.queue(|w: &mut World| {
                if let Some(mut e) = w.get_resource_mut::<crate::mission::MissionEnd>() {
                    e.ask_replay();
                }
            });
        }
        "stats" => {
            // stats TWEAK: the campaign's statistics screen (`Twk_M1_Overseers`...)
            if let Some(tweak) = cmd.get(1).cloned() {
                commands.queue(move |w: &mut World| {
                    w.write_message(crate::mission::ShowMissionStats { tweak, op: 0 });
                });
            }
        }
        "pad" | "stick" => {
            // (tests) pad <a|b|x|y|lb|rb|lt|rt|ls|rs|back|start|up|down|left|right> [secs]: a
            // pad's button held; stick <left|right> X Y [secs]: a stick pushed (`pad`)
            use bevy::input::gamepad::GamepadButton as B;
            let secs = |i: usize| cmd.get(i).and_then(|v| v.parse::<f32>().ok());
            let (button, left, right) = if cmd[0] == "pad" {
                let b = match cmd.get(1).map(|s| s.as_str()).unwrap_or("") {
                    "a" => Some(B::South),
                    "b" => Some(B::East),
                    "x" => Some(B::West),
                    "y" => Some(B::North),
                    "lb" => Some(B::LeftTrigger),
                    "rb" => Some(B::RightTrigger),
                    "lt" => Some(B::LeftTrigger2),
                    "rt" => Some(B::RightTrigger2),
                    "ls" => Some(B::LeftThumb),
                    "rs" => Some(B::RightThumb),
                    "back" => Some(B::Select),
                    "start" => Some(B::Start),
                    "up" => Some(B::DPadUp),
                    "down" => Some(B::DPadDown),
                    "left" => Some(B::DPadLeft),
                    "right" => Some(B::DPadRight),
                    _ => None,
                };
                (b.map(|b| (b, secs(2).unwrap_or(0.1))), None, None)
            } else {
                let v = (Vec2::new(f(2), f(3)), secs(4).unwrap_or(0.5));
                if cmd.get(1).is_some_and(|s| s == "right") { (None, None, Some(v)) } else { (None, Some(v), None) }
            };
            commands.queue(move |w: &mut World| {
                let mut vp = w.resource_mut::<crate::pad::VirtualPad>();
                if let Some(b) = button {
                    vp.buttons.push(b);
                }
                if left.is_some() {
                    vp.left = left;
                }
                if right.is_some() {
                    vp.right = right;
                }
            });
        }
        "travel" => {
            // leave for another map as the level scripts would: travel MAP [START] (start 0)
            if let Some(map) = cmd.get(1) {
                let start = cmd.get(2).and_then(|v| v.parse().ok()).unwrap_or(0);
                commands.queue({
                    let map = map.clone();
                    move |w: &mut World| {
                        w.write_message(crate::mission::TravelRequest { map, start });
                    }
                });
            }
        }
        "look" => {
            p.yaw = f(1);
            p.pitch = f(2);
        }
        "pitch" => {
            // pitch DEG: the view's pitch alone (degrees, up positive)
            p.pitch = f(1).to_radians();
        }
        "aimbolt" => {
            // Aim at the nearest recoverable bolt without moving or granting ammo.
            commands.queue(|w: &mut World| {
                let mut cameras = w.query_filtered::<&GlobalTransform, With<crate::player::PlayerCamera>>();
                let Some(eye) = cameras.iter(w).next().map(|c| c.translation()) else { return };
                let mut bolts = w.query::<(&crate::powers::Projectile, &Transform)>();
                let target = bolts.iter(w).filter(|(b, _)| b.recoverable).map(|(_, t)| t.translation)
                    .min_by(|a, b| a.distance_squared(eye).total_cmp(&b.distance_squared(eye)));
                let Some(at) = target else { warn!("script: no recoverable bolt"); return };
                let mut players = w.query::<&mut crate::player::Player>();
                if let Ok(mut p) = players.single_mut(w) {
                    let to = at - eye;
                    p.yaw = (-to.x).atan2(-to.z);
                    p.pitch = (to.y / to.length().max(0.001)).clamp(-1.0, 1.0).asin();
                    info!("script: aiming at recoverable bolt {at:.2}, distance {:.2}", to.length());
                }
            });
        }
        "krust" => {
            // krust [D] [N]: hover D m (default 8) in front of the nearest river krust (or the
            // level's N-th), looking at it
            let d = if cmd.len() > 1 { f(1) } else { 8.0 };
            let mut list: Vec<_> = krusts.iter().map(|(k, g)| (g.translation(), k.facing, k.index(), k.body())).collect();
            list.sort_by(|a, b| a.0.distance(t.translation).total_cmp(&b.0.distance(t.translation)));
            let pick = if cmd.len() > 2 { list.iter().find(|k| k.2 == f(2) as u32) } else { list.first() };
            if let Some(&(at, facing, _, body)) = pick {
                let dir = facing.with_y(0.0).normalize_or(Vec3::X);
                t.translation = at + dir * d + Vec3::Y * 0.6;
                p.velocity = Vec3::ZERO;
                p.noclip = true;
                // at its body (where shots strike)
                let aim = strikeables.get(body).map(|(_, g)| g.translation()).unwrap_or(at + Vec3::Y * 0.5);
                let to = aim - (t.translation + Vec3::Y * 0.6);
                p.yaw = (-to.x).atan2(-to.z);
                p.pitch = (to.y / to.length().max(1e-3)).asin();
                info!("script: krust at {at:.2}, player at {:.2}", t.translation);
            }
        }
        "usable" => {
            // usable [LABEL]: stand 1.3 m from the nearest usable object (its label holding
            // LABEL), on its open side, looking at it
            let want = cmd.get(1).map(|s| s.to_ascii_lowercase());
            let dist = if cmd.len() > 2 { f(2) } else { 1.3 };
            let label = |r: &crate::usables::UsableRig| level.as_ref().and_then(|l| l.scene.usables.get(r.index() as usize)).map(|u| u.label.to_ascii_lowercase()).unwrap_or_default();
            // (`#N`: the usable of that index)
            let index = want.as_ref().and_then(|w| w.strip_prefix('#')).and_then(|n| n.parse::<u32>().ok());
            let near = usable_rigs
                .iter()
                .filter(|r| match index {
                    Some(n) => r.index() == n,
                    None => want.as_ref().is_none_or(|w| label(r).contains(w.as_str())),
                })
                .min_by(|a, b| a.center().distance(t.translation).total_cmp(&b.center().distance(t.translation)));
            if let Some(r) = near {
                let c = r.center();
                let ctx = rapier.single().ok();
                let walls = bevy_rapier3d::prelude::QueryFilter::default().groups(bevy_rapier3d::prelude::CollisionGroups::new(bevy_rapier3d::prelude::Group::ALL, crate::level::GROUP_WORLD));
                // the side with room to stand
                let mut best = None;
                // (from outside its own body: room in front, and floor under the spot)
                let mut best_room = 0.0;
                for k in 0..16 {
                    let dir = Quat::from_rotation_y(k as f32 * std::f32::consts::FRAC_PI_8) * Vec3::X;
                    let Some(cx) = ctx.as_ref() else { break };
                    let from = c + dir * 0.6;
                    let room = cx.cast_ray(from, dir, 2.0, true, walls).map(|(_, toi)| toi).unwrap_or(2.0);
                    let floor = cx.cast_ray(c + dir * dist, Vec3::NEG_Y, 2.5, true, walls).is_some();
                    // (and nothing between it and the spot but itself)
                    let back = cx.cast_ray(c + dir * dist, -dir, dist - 0.6, true, walls).is_none();
                    if floor && back && room > best_room {
                        best_room = room;
                        best = Some(dir);
                    }
                }
                let dir = best.unwrap_or(Vec3::X);
                let at = c + dir * dist;
                t.translation = at.with_y(c.y.max(at.y) + 0.3);
                p.velocity = Vec3::ZERO;
                p.noclip = true;
                let to = c - (t.translation + Vec3::Y * crate::player::STAND_EYE);
                p.yaw = (-to.x).atan2(-to.z);
                p.pitch = (to.y / to.length().max(1e-3)).asin();
                info!("script: usable #{} {} at {c:.2}, from {dir:.2} (room {best_room:.1})", r.index(), label(r));
            }
        }
        "wall" => {
            // wall [D]: stand on the floor D m (default 6) before the nearest wall of light,
            // looking at its eye
            let d = if cmd.len() > 1 { f(1) } else { 6.0 };
            let near = devices
                .list
                .iter()
                .filter_map(|dv| dv.wall_face().map(|w| (dv, w)))
                .min_by(|a, b| a.1 .0.distance(t.translation).total_cmp(&b.1 .0.distance(t.translation)));
            if let Some((dv, (mid, through))) = near {
                let flat = through.with_y(0.0).normalize_or(Vec3::X);
                let side = if (t.translation - mid).dot(flat) < 0.0 { -1.0 } else { 1.0 };
                let base = Vec3::from(dv.def.position).y;
                let at = (mid + flat * side * d).with_y(base + crate::player::STAND_HALF + crate::player::RADIUS + 0.05);
                t.translation = at;
                p.velocity = Vec3::ZERO;
                p.noclip = true;
                let eye = Vec3::from(dv.def.detect_at) + Vec3::Y * 1.0;
                let to = eye - (at + Vec3::Y * crate::player::STAND_EYE);
                p.yaw = (-to.x).atan2(-to.z);
                p.pitch = (to.y / to.length().max(1e-3)).asin();
                info!("script: wall {} mid {mid:.2}, player at {at:.2}", dv.def.actor);
            }
        }
        "ledge" => {
            // ledge [LOW] [HIGH] [crouch]: stand on this floor before the nearest edge LOW-HIGH m (default
            // 0.55-2.3) high that Corvo could mantle onto, facing it
            let lo = if cmd.len() > 1 { f(1) } else { 0.55 };
            let hi = if cmd.len() > 2 { f(2) } else { 2.3 };
            // (`crouch`: only an edge with no room to stand on)
            let low_room = cmd.get(3).is_some_and(|s| s == "crouch");
            let (Ok(ctx), Ok(pe)) = (rapier.single(), player_ent.single()) else { return };
            let world = bevy_rapier3d::prelude::QueryFilter::default().exclude_collider(pe).exclude_sensors().groups(bevy_rapier3d::prelude::CollisionGroups::new(bevy_rapier3d::prelude::Group::ALL, crate::level::GROUP_WORLD | crate::level::GROUP_PROP));
            let feet = t.translation.y - crate::player::STAND_HALF - crate::player::RADIUS;
            let mut found = None;
            'search: for r in 1..120 {
                for a in 0..32 {
                    let dir = Quat::from_rotation_y(a as f32 * std::f32::consts::TAU / 32.0) * Vec3::NEG_Z;
                    let c = t.translation.with_y(feet + 1.0) + dir * r as f32 * 0.5;
                    let Some((_, hit)) = ctx.cast_ray_and_get_normal(c, Vec3::NEG_Y, 4.0, true, world) else { continue };
                    let floor = hit.point.y;
                    if hit.time_of_impact < 0.05 || hit.normal.y < 0.95 {
                        continue;
                    }
                    // flat floor, and room to stand
                    let stand = Transform::from_xyz(c.x, floor + crate::player::STAND_HALF + crate::player::RADIUS + 0.04, c.z);
                    let mut blocked = false;
                    let body = bevy_rapier3d::prelude::Collider::capsule_y(crate::player::STAND_HALF, crate::player::RADIUS);
                    ctx.intersect_shape(stand.translation, Quat::IDENTITY, &*body.raw, world, |_| {
                        blocked = true;
                        false
                    });
                    if blocked {
                        continue;
                    }
                    for k in 0..16 {
                        let yaw = k as f32 * std::f32::consts::TAU / 16.0;
                        if let Some((_, h, crouch)) = crate::player::mantle_dest(&ctx, pe, &stand, yaw, 0.0, crate::player::Body::Stand, None).filter(|(_, h, c)| (lo..=hi).contains(h) && (!low_room || *c != crate::player::Body::Stand)) {
                            found = Some((stand.translation, yaw, h, crouch != crate::player::Body::Stand));
                            break 'search;
                        }
                    }
                }
            }
            match found {
                Some((at, yaw, h, crouch)) => {
                    t.translation = at;
                    p.velocity = Vec3::ZERO;
                    p.noclip = false;
                    p.yaw = yaw;
                    p.pitch = -0.2;
                    info!("script: ledge {h:.2} m{} from {at:.2}", if crouch { " (crouched)" } else { "" });
                }
                None => info!("script: no ledge {lo}-{hi} m"),
            }
        }
        "crawlspot" => {
            // (tests) crawlspot [D]: sneaking, D m (default 1.5) before the nearest floor where only a
            // crawl fits (under a table, a pipe), facing it
            let d = if cmd.len() > 1 { f(1) } else { 1.5 };
            let (Ok(ctx), Ok(pe)) = (rapier.single(), player_ent.single()) else { return };
            use crate::player::{body_fits, Body};
            let world = bevy_rapier3d::prelude::QueryFilter::default().exclude_collider(pe).exclude_sensors().groups(bevy_rapier3d::prelude::CollisionGroups::new(bevy_rapier3d::prelude::Group::ALL, crate::level::GROUP_WORLD | crate::level::GROUP_PROP));
            let feet0 = t.translation.y - p.body().depth();
            let floor = |c: Vec3| ctx.cast_ray(c, Vec3::NEG_Y, 2.5, true, world).filter(|(_, toi)| *toi > 0.0).map(|(_, toi)| c - Vec3::Y * toi);
            let mut found = None;
            'search: for r in 1..160 {
                for a in 0..32 {
                    let dir = Quat::from_rotation_y(a as f32 * std::f32::consts::TAU / 32.0) * Vec3::NEG_Z;
                    // (under something: the floor found from just under a crawl's top)
                    let Some(under) = floor(Vec3::new(t.translation.x, feet0 + 0.6, t.translation.z) + dir * r as f32 * 0.4) else { continue };
                    // (something overhead lower than a sneak, higher than a crawl)
                    let roof = ctx.cast_ray(under + Vec3::Y * 0.05, Vec3::Y, 1.3, true, world).map(|(_, toi)| toi + 0.05);
                    if !roof.is_some_and(|h| h > 0.75 && h < 1.25) || !body_fits(&ctx, pe, under, Body::Crawl) {
                        continue;
                    }
                    // a spot before it, back the way, where a sneak fits on the same floor
                    let Some(at) = floor(under - dir * d + Vec3::Y * 1.0).filter(|f| (f.y - under.y).abs() < 0.15) else { continue };
                    if body_fits(&ctx, pe, at, Body::Sneak) && ctx.cast_ray(at + Vec3::Y * 0.3, dir, d, true, world).is_none() {
                        found = Some((at, under, dir));
                        break 'search;
                    }
                }
            }
            match found {
                Some((at, under, dir)) => {
                    p.crouched = true;
                    p.crawl = false;
                    t.translation = at + Vec3::Y * (Body::Sneak.depth() + 0.03);
                    commands.queue(move |w: &mut World| {
                        w.entity_mut(pe).insert(Body::Sneak.collider());
                    });
                    p.velocity = Vec3::ZERO;
                    p.noclip = false;
                    p.yaw = (-dir.x).atan2(-dir.z);
                    p.pitch = -0.2;
                    info!("script: crawlspot under {under:.2} from {at:.2}");
                }
                None => info!("script: no crawlspot"),
            }
        }
        "trap" => {
            // trap [wire|launcher] [D] [N]: stand on the floor D m (default 2.5) before the
            // nearest tripwire (or trap N), facing across it (or before the nearest launcher,
            // looking at it)
            let launcher = cmd.get(1).is_some_and(|s| *s == "launcher");
            let d = if cmd.len() > 2 { f(2) } else { 2.5 };
            let only = cmd.get(3).and_then(|s| s.parse::<u32>().ok());
            let near = traps
                .iter()
                .filter(|(tp, _)| tp.wire().is_none() == launcher && only.is_none_or(|n| tp.index() == n))
                .min_by(|a, b| a.1.translation.distance(t.translation).total_cmp(&b.1.translation.distance(t.translation)));
            if let Some((tp, tt)) = near {
                let floor = tt.translation.y;
                let (mid, across) = match tp.wire() {
                    Some((a, b)) => ((a + b) * 0.5, (b - a).cross(Vec3::Y).normalize_or(Vec3::X)),
                    None => (tt.translation + Vec3::Y * 0.4, tt.rotation * Vec3::X),
                };
                // the side he's on
                let side = if (t.translation - mid).dot(across) < 0.0 { -1.0 } else { 1.0 };
                let at = (mid + across * side * d).with_y(floor + crate::player::STAND_HALF + crate::player::RADIUS + 0.02);
                t.translation = at;
                p.velocity = Vec3::ZERO;
                p.noclip = false;
                let to = mid - (at + Vec3::Y * crate::player::STAND_EYE);
                p.yaw = (-to.x).atan2(-to.z);
                p.pitch = (to.y / to.length().max(1e-3)).asin();
                info!("script: trap {} at {mid:.2}, player at {at:.2}", tp.describe());
            }
        }
        "prop" => {
            // prop [NAME]: stand 1.3 m from the nearest loose prop (its name containing NAME),
            // on a side with floor and a clear view, looking at it
            let want = cmd.get(1).map(|s| s.to_ascii_lowercase());
            let names = |p: &crate::props::Prop| level.as_ref().and_then(|l| l.scene.movables.get(p.index)).map(|m| (m.name.to_ascii_lowercase(), m.fixed)).unwrap_or_default();
            let mut list: Vec<_> = props
                .iter()
                .filter(|(p, _)| {
                    let (n, fixed) = names(p);
                    // (a name finds the fixed breakables too)
                    match want.as_ref() {
                        Some(w) => n.contains(w.as_str()),
                        None => !fixed,
                    }
                })
                .map(|(_, pt)| pt.translation)
                .collect();
            list.sort_by(|a, b| a.distance(t.translation).total_cmp(&b.distance(t.translation)));
            let walls = bevy_rapier3d::prelude::QueryFilter::default().groups(bevy_rapier3d::prelude::CollisionGroups::new(bevy_rapier3d::prelude::Group::ALL, crate::level::GROUP_WORLD));
            if let Ok(ctx) = rapier.single() {
                'found: for at in list.iter().take(12) {
                    for k in 0..8 {
                        let a = k as f32 * std::f32::consts::FRAC_PI_4;
                        let eye = *at + Vec3::new(a.cos() * 1.3, 0.5, a.sin() * 1.3);
                        let to = *at + Vec3::Y * 0.1 - eye;
                        if ctx.cast_ray(eye, to.normalize(), to.length() - 0.15, true, walls).is_some() {
                            continue;
                        }
                        let Some((_, down)) = ctx.cast_ray(eye, Vec3::NEG_Y, 2.0, true, walls) else { continue };
                        let floor = eye.y - down;
                        t.translation = Vec3::new(eye.x, floor + crate::player::STAND_HALF + crate::player::RADIUS + 0.05, eye.z);
                        p.velocity = Vec3::ZERO;
                        let to = *at + Vec3::Y * 0.1 - (t.translation + Vec3::Y * 0.6);
                        p.yaw = (-to.x).atan2(-to.z);
                        p.pitch = (to.y / to.length().max(1e-3)).asin();
                        info!("script: prop at {at:.2}, player at {:.2}", t.translation);
                        break 'found;
                    }
                }
            }
        }
        "possess" => {
            // possess fish|krust|rat|white|npc: select a test host directly.
            let kind = cmd.get(1).map(|s| s.as_str()).unwrap_or("rat");
            if kind == "npc" {
                let near = npc_ents.iter().filter(|(_, n, _)| !n.is_down())
                    .min_by(|a, b| a.2.translation.distance_squared(t.translation).total_cmp(&b.2.translation.distance_squared(t.translation)));
                if let Some((host, npc, _)) = near {
                    info!("script: possess NPC {} spawner {}", npc.name, npc.spawner);
                    commands.queue(move |w: &mut World| { w.write_message(crate::possession::PossessRequest { host, level: 2 }); });
                } else { warn!("script: no standing NPC to possess"); }
                return;
            }
            if kind == "white" {
                let at = t.translation;
                commands.queue(move |w: &mut World| {
                    let mut q = w.query_filtered::<(Entity, &GlobalTransform), With<crate::swarm::WhiteRat>>();
                    let rats: Vec<_> = q.iter(w).map(|(e, t)| (e, t.translation())).collect();
                    if let Some((host, _)) = rats.iter().min_by(|a, b| a.1.distance_squared(at).total_cmp(&b.1.distance_squared(at))) {
                        w.write_message(crate::possession::PossessRequest { host: *host, level: 1 });
                        info!("script: possess white rat ({} white rats present)", rats.len());
                    } else { warn!("script: no white rats present"); }
                });
                return;
            }
            let near = hosts
                .iter()
                .filter(|(_, h, _)| match kind {
                    "fish" => h.fish,
                    "krust" => h.rooted,
                    _ => !h.fish && !h.rooted,
                })
                .min_by(|a, b| a.2.translation().distance(t.translation).total_cmp(&b.2.translation().distance(t.translation)));
            if let Some((e, _, g)) = near {
                info!("script: possess {kind} at {:.2}", g.translation());
                commands.queue(move |w: &mut World| {
                    w.write_message(crate::possession::PossessRequest { host: e, level: 1 });
                });
            }
        }
        "aimpart" => {
            // (tests) aim at the nearest breakable part a character carries (a tallboy's tank)
            // (`aimpart tank`: only those that burst)
            let tank = cmd.get(1).is_some_and(|a| a == "tank");
            commands.queue(move |w: &mut World| {
                let Some((pe, eye)) = w.query_filtered::<(Entity, &Transform), With<crate::player::Player>>().iter(w).next().map(|(e, t)| (e, t.translation + Vec3::Y * 0.6)) else { return };
                let level = w.get_resource::<crate::level::LevelInfo>().map(|l| l.scene.npc_types.iter().map(|t| t.attachments.iter().map(|a| a.breaks.as_ref().is_some_and(|b| b.blast.is_some())).collect::<Vec<_>>()).collect::<Vec<_>>()).unwrap_or_default();
                let bursts = |p: &crate::npcparts::NpcAttached| level.get(p.npc_type as usize).and_then(|t| t.get(p.index)).copied().unwrap_or(false);
                let Some(at) = w.query::<(&GlobalTransform, &crate::npcparts::NpcAttached)>().iter(w).filter(|(_, p)| !tank || bursts(p)).map(|(g, _)| g.translation()).min_by(|a, b| a.distance(eye).total_cmp(&b.distance(eye))) else { return };
                let to = at - eye;
                if let Some(mut p) = w.get_mut::<crate::player::Player>(pe) {
                    p.yaw = (-to.x).atan2(-to.z);
                    p.pitch = (to.y / to.length().max(1e-3)).asin();
                }
                info!("script: aimpart at {at:.2}");
            });
        }
        "aimtank" => {
            // (tests) aim at the nearest factory tank in the air (Oil Drop)
            commands.queue(move |w: &mut World| {
                let Some((pe, eye)) = w.query_filtered::<(Entity, &Transform), With<crate::player::Player>>().iter(w).next().map(|(e, t)| (e, t.translation + Vec3::Y * 0.6)) else { return };
                let bodies: Vec<Entity> = w.query::<&crate::props::Prop>().iter(w).filter(|p| p.is_live()).filter_map(|p| p.body().0).collect();
                let Some(at) = bodies.iter().filter_map(|b| w.get::<Transform>(*b).map(|t| t.translation)).min_by(|a, b| a.distance(eye).total_cmp(&b.distance(eye))) else { return };
                let to = at - eye;
                if let Some(mut p) = w.get_mut::<crate::player::Player>(pe) {
                    p.yaw = (-to.x).atan2(-to.z);
                    p.pitch = (to.y / to.length().max(1e-3)).asin();
                }
                info!("script: aimtank at {at:.2}");
            });
        }
        "lookat" => {
            // aim the view at a world point (camera height above the player origin)
            let eye = t.translation + Vec3::Y * 0.6;
            let to = Vec3::new(f(1), f(2), f(3)) - eye;
            p.yaw = (-to.x).atan2(-to.z);
            p.pitch = (to.y / to.length().max(1e-3)).asin();
        }
        "face" => {
            // face [NAME [DY [YAW]]]: aim the view at the nearest standing character (whose name
            // or pawn holds NAME), DY above its middle (0.6: its head; -0.6 its legs), YAW
            // degrees to the left of it
            let named = cmd.get(1).cloned().unwrap_or_default();
            let dy = cmd.get(2).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.6);
            let eye = t.translation + Vec3::Y * 0.6;
            if let Some((_, at)) = npcs
                .iter()
                .filter(|(n, _, _)| !n.is_down() && (named.is_empty() || n.name.contains(&named) || n.pawn.contains(&named)))
                .map(|(_, nt, _)| (nt.translation.distance(t.translation), nt.translation + Vec3::Y * dy))
                .min_by(|a, b| a.0.total_cmp(&b.0))
            {
                let to = at - eye;
                p.yaw = (-to.x).atan2(-to.z) + cmd.get(3).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0).to_radians();
                p.pitch = (to.y / to.length().max(1e-3)).asin();
            }
        }
        "walk" => script.held.push((Input::Key(KeyCode::KeyW), f(1))),
        "attack" => script.held.push((Input::Mouse(MouseButton::Left), 0.05)),
        "block" => script.held.push((Input::Key(KeyCode::ControlLeft), f(1))),
        "rmb" => script.held.push((Input::Mouse(MouseButton::Right), 0.05)),
        "killcam" => {
            // (tests) killcam N: the Kill Cam Mode option for this run (0 off, 1 normal, 2 frequent)
            let mode = f(1) as u8;
            commands.queue(move |w: &mut World| w.resource_mut::<crate::settings::Settings>().kill_cam = mode);
        }
        "rmbhold" => script.held.push((Input::Mouse(MouseButton::Right), f(1))),
        "lmbhold" => script.held.push((Input::Mouse(MouseButton::Left), f(1))),
        "mmbhold" => script.held.push((Input::Mouse(MouseButton::Middle), f(1))),
        "bind" => {
            // (tests) bind ACT INPUT: an action (its `PSI_GBA_` name: Primary, OpenNotes, Shortcut_0)
            // bound to a key, a mouse button or the wheel (their settings names: KeyG,
            // RightMouseButton, MouseScrollUp, None) for this run, the settings file untouched
            let (act, to) = (cmd.get(1).cloned().unwrap_or_default(), cmd.get(2).cloned().unwrap_or_default());
            commands.queue(move |w: &mut World| {
                let Some(a) = crate::bindings::Act::ALL.iter().copied().find(|a| a.psi().eq_ignore_ascii_case(&act)) else { return };
                let mut s = w.resource::<crate::settings::Settings>().clone();
                let Some(b) = crate::bindings::parse_bind(&to) else { return };
                crate::bindings::Bindings::rebind(&mut s, a, b);
                w.resource_mut::<crate::bindings::Bindings>().reload(&s);
                let b = w.resource::<crate::bindings::Bindings>().clone();
                crate::bindings::set_current(&b);
                info!("script: {act} bound to {to}");
            });
        }
        "scroll" => {
            // (tests) scroll N: the mouse wheel turned N notches (up positive)
            let y = f(1);
            commands.queue(move |w: &mut World| {
                w.write_message(bevy::input::mouse::MouseWheel { unit: bevy::input::mouse::MouseScrollUnit::Line, x: 0.0, y, window: Entity::PLACEHOLDER, phase: bevy::input::touch::TouchPhase::Moved });
            });
        }
        "key" | "hold" => {
            if let Some(k) = cmd.get(1).and_then(|s| key_of(s)) {
                let secs = if cmd[0] == "hold" { f(2) } else { 0.05 };
                keys.press(k);
                script.held.push((Input::Key(k), secs));
            }
        }
        // (god 0: mortal again)
        "god" => script.god = cmd.get(1).is_none_or(|s| s != "0"),
        "sheathe" => {
            // (tests) sheathe [0]: the hands emptied as the scripts empty them
            // (`DisSeqAct_EquipItemType`), or the sword drawn again
            stats.sheathed = cmd.get(1).is_none_or(|v| v != "0");
        }
        "health" => {
            // health N: set Corvo's health (tests: the near-death effects)
            script.god = false;
            stats.health = f(1).clamp(0.0, stats.max_health);
        }
        "die" => {
            // die: Corvo falls (tests: the game over menu)
            stats.health = 0.0;
            stats.dead = true;
        }
        "hurt" => {
            // hurt D ANGLE [big]: a blow of D from ANGLE degrees off his view (clockwise; tests: the
            // damage feedback)
            let a = f(2).to_radians();
            let (fwd, right) = (Vec3::new(-p.yaw.sin(), 0.0, -p.yaw.cos()), Vec3::new(p.yaw.cos(), 0.0, -p.yaw.sin()));
            let damage = f(1).min((stats.health - 1.0).max(0.0));
            stats.take_damage(damage);
            let from = t.translation + (fwd * a.cos() + right * a.sin()) * 2.0;
            stats.hit_from = Some(from);
            // (the side it came from, as a real blow's)
            stats.blow = (stats.blow.0.wrapping_add(1), crate::combat::side_of(from, t.translation, p.yaw));
            // (hurt D ANGLE big: a big blow's vulnerable spell, its grade, too)
            if cmd.get(3).map(String::as_str) == Some("big") {
                stats.vulnerable = stats.vulnerable.max(2.5);
            }
        }
        "epp" => {
            // epp <Epp_Knocked|Epp_Weepers|...> [0|1]: a scripted screen effect off / on
            // (`DisSeqAct_PostProcess`)
            if let Some(name) = cmd.get(1).cloned() {
                let on = cmd.get(2).is_none_or(|v| v != "0");
                commands.queue(move |w: &mut World| {
                    if let Some(mut vm) = w.get_resource_mut::<crate::kismet::Vm>() {
                        vm.post_effects.retain(|x| *x != name);
                        if on {
                            if name == "Epp_Knocked" {
                                vm.knocked_until = vm.time + crate::kismet::KNOCK_TIME;
                            }
                            vm.post_effects.push(name);
                        }
                    }
                });
            }
        }
        "jump" => commands.queue(|w: &mut World| w.resource_mut::<crate::player::VirtualInput>().jump = true),
        // kuwa: the original's debug exec `KUWA` (the painterly post-process branch on / off)
        "kuwa" => commands.queue(|w: &mut World| {
            let mut k = w.resource_mut::<crate::kuwahara::KuwaSwitch>();
            k.0 = !k.0;
        }),
        "ko" => {
            // knock out the nearest standing NPC (a sleep dart); `ko NAME`: the nearest whose name
            // or pawn holds NAME
            let named = cmd.get(1).cloned().unwrap_or_default();
            if let Some((e, _)) = npc_ents.iter().filter(|(_, n, _)| !n.is_down() && (named.is_empty() || n.name.contains(&named) || n.pawn.contains(&named))).map(|(e, _, nt)| (e, nt.translation.distance(t.translation))).min_by(|a, b| a.1.total_cmp(&b.1)) {
                let from = t.translation;
                commands.queue(move |w: &mut World| {
                    w.write_message(crate::gameplay::NpcHit { npc: e, damage: 0.0, kind: crate::gameplay::HitKind::SleepDart, from });
                });
            }
        }
        "unplug" => {
            // (tests) unplug: the whale oil tank out of the receptacle nearest Corvo, taken away
            let near = devices.list.iter().enumerate().filter(|(_, r)| r.def.kind == "Receptacle" && r.has_tank).min_by(|a, b| Vec3::from(a.1.def.position).distance(t.translation).total_cmp(&Vec3::from(b.1.def.position).distance(t.translation)));
            if let Some(tank) = near.and_then(|(i, _)| devices.tank_of(i)) {
                info!("script: unplug the tank of receptacle {}", near.map_or(0, |n| n.0));
                commands.entity(tank).try_despawn();
            }
        }
        "noise" => {
            // (tests) noise KIND [RADIUS]: a noise where Corvo stands (anomaly, threat, danger,
            // rattle, help, alarm; 15 m)
            use crate::gameplay::NoiseKind;
            let kind = match cmd.get(1).map(|s| s.as_str()) {
                Some("threat") => NoiseKind::Threatening,
                Some("danger") => NoiseKind::Danger,
                Some("rattle") => NoiseKind::DeathRattle,
                Some("help") => NoiseKind::Help,
                Some("alarm") => NoiseKind::Alarm,
                _ => NoiseKind::Anomaly,
            };
            let radius = cmd.get(2).and_then(|v| v.parse().ok()).unwrap_or(15.0);
            let pos = t.translation;
            commands.queue(move |w: &mut World| {
                w.write_message(crate::gameplay::Noise { corvo: false, pos, radius, kind });
            });
            info!("script: noise {kind:?} {radius} m");
        }
        "danger" => {
            // (tests) danger [RADIUS] [SECS]: a danger zone about where Corvo stands (12 m, 5 s)
            let radius = cmd.get(1).and_then(|v| v.parse().ok()).unwrap_or(12.0);
            let secs = cmd.get(2).and_then(|v| v.parse().ok()).unwrap_or(5.0);
            let at = t.translation;
            commands.queue(move |w: &mut World| {
                let me = w.spawn(DespawnOnExit(crate::GameState::InGame)).id();
                w.resource_mut::<crate::danger::DangerZones>().sphere(me, secs, at, radius);
            });
            info!("script: danger zone {radius} m, {secs} s");
        }
        "killnpc" => {
            // (tests) killnpc [NAME]: the nearest standing character killed by Corvo's blade
            let named = cmd.get(1).cloned().unwrap_or_default();
            if let Some((e, at)) = npc_ents.iter().filter(|(_, n, _)| !n.is_down() && (named.is_empty() || n.name.contains(&named) || n.pawn.contains(&named))).map(|(e, _, nt)| (e, nt.translation)).min_by(|a, b| a.1.distance(t.translation).total_cmp(&b.1.distance(t.translation))) {
                let from = t.translation;
                commands.queue(move |w: &mut World| {
                    w.write_message(crate::gameplay::NpcHit { npc: e, damage: 999.0, kind: crate::gameplay::HitKind::Sword, from });
                });
                info!("script: killnpc at {at:.1}");
            }
        }
        "behind" | "front" | "side" => {
            // nearest standing NPC (optionally skipping the first N)
            let skip = f(1) as usize;
            // `behind N` skips the N nearest; `behind lone` picks the nearest NPC with nobody within 8 m
            let lone = cmd.get(1).map(|s| s == "lone").unwrap_or(false);
            // `behind NAME`: the nearest whose name or pawn holds NAME
            let named = cmd.get(1).filter(|s| *s != "lone" && s.parse::<usize>().is_err()).cloned().unwrap_or_default();
            let all: Vec<Vec3> = npcs.iter().filter(|(n, _, _)| !n.is_down()).map(|(_, nt, _)| nt.translation).collect();
            let mut list: Vec<_> = npcs
                .iter()
                .filter(|(n, _, _)| !n.is_down() && (n.hostile() || !named.is_empty()))
                .filter(|(n, _, _)| named.is_empty() || n.name.contains(&named) || n.pawn.contains(&named))
                .filter(|(_, nt, _)| !lone || all.iter().filter(|p| p.distance(nt.translation) < 8.0).count() <= 1)
                .map(|(n, nt, _)| (nt.translation.distance(t.translation), n.forward(), nt.translation))
                .collect();
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, fwd, pos)) = list.get(skip) {
                // (`side`: 3 m off its right, a little ahead: its sight seen across)
                let mut at = match cmd[0].as_str() {
                    "behind" => *pos + *fwd * -cmd.get(2).and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.25),
                    "side" => *pos + *fwd * 1.0 + Vec3::new(-fwd.z, 0.0, fwd.x) * 3.0,
                    // (`front N D`: D m before it)
                    _ => *pos + *fwd * cmd.get(2).and_then(|s| s.parse::<f32>().ok()).unwrap_or(3.0),
                }
                .with_y(pos.y);
                // (further than 3 m before or behind it: the furthest spot up to there with a
                // floor, room to stand and a clear line to it)
                let far = cmd.get(2).and_then(|s| s.parse::<f32>().ok()).filter(|d| matches!(cmd[0].as_str(), "front" | "behind") && *d > 3.0);
                let way = if cmd[0] == "behind" { -*fwd } else { *fwd };
                if let (Some(far), Ok(ctx), Ok(pe)) = (far, rapier.single(), player_ent.single()) {
                    let world = bevy_rapier3d::prelude::QueryFilter::default().exclude_collider(pe).exclude_sensors().groups(bevy_rapier3d::prelude::CollisionGroups::new(bevy_rapier3d::prelude::Group::ALL, crate::level::GROUP_WORLD | crate::level::GROUP_PROP));
                    let body = bevy_rapier3d::prelude::Collider::capsule_y(crate::player::STAND_HALF, crate::player::RADIUS * 0.9);
                    let eye = *pos + Vec3::Y * 0.72;
                    let log = std::env::var("DH_FRONT_LOG").is_ok();
                    let mut d = far;
                    while d >= 3.0 {
                        let c = *pos + way * d + Vec3::Y * 1.0;
                        if let Some((_, toi)) = ctx.cast_ray(c, Vec3::NEG_Y, 3.0, true, world) {
                            let stand = c - Vec3::Y * (toi - crate::player::STAND_HALF - crate::player::RADIUS - 0.04);
                            let mut blocked = false;
                            ctx.intersect_shape(stand + Vec3::Y * 0.1, Quat::IDENTITY, &*body.raw, world, |_| {
                                blocked = true;
                                false
                            });
                            let to = stand + Vec3::Y * 0.6 - eye;
                            let seen = ctx.cast_ray(eye, to.normalize_or_zero(), to.length(), true, world).is_none();
                            if log {
                                info!("script: {d:.1} m: floor {toi:.2} below, blocked {blocked}, seen {seen}");
                            }
                            if !blocked && toi > 0.05 && seen {
                                at = stand;
                                break;
                            }
                        }
                        d -= 0.5;
                    }
                }
                t.translation = at;
                let to = (*pos - t.translation).with_y(0.0);
                p.yaw = (-to.x).atan2(-to.z);
                p.pitch = -0.15;
                p.noclip = false;
                p.velocity = Vec3::ZERO;
                info!("script: {} npc at {pos:.1}", cmd[0]);
            }
        }
        "take" => {
            // (tests) take [LABEL]: the nearest pickup whose label holds LABEL taken as if used
            let named = cmd.get(1).cloned().unwrap_or_default().to_ascii_lowercase();
            let here = t.translation;
            commands.queue(move |w: &mut World| {
                let mut q = w.query::<(Entity, &crate::interact::Pickup, &Transform)>();
                let best = q.iter(w).filter(|(_, p, _)| p.label.to_ascii_lowercase().contains(&named)).min_by(|a, b| a.2.translation.distance(here).total_cmp(&b.2.translation.distance(here))).map(|(e, p, _)| (e, p.label.clone()));
                if let Some((e, label)) = best {
                    w.resource_mut::<crate::interact::ForceUse>().0 = Some(e);
                    info!("script: take {label}");
                }
            });
        }
        "pickup" | "door" | "use" | "body" => {
            let target = if cmd[0] == "pickup" {
                pickups.iter().filter(|(_, pickup)| match cmd.get(1).map(String::as_str) {
                    Some("health") => matches!(pickup.kind, crate::interact::PickupKind::HealthElixir),
                    Some("mana") => matches!(pickup.kind, crate::interact::PickupKind::ManaElixir),
                    Some("ammo") => matches!(pickup.kind, crate::interact::PickupKind::Ammo(_)),
                    Some("rune") => matches!(pickup.kind, crate::interact::PickupKind::Rune),
                    Some("charm") => matches!(pickup.kind, crate::interact::PickupKind::BoneCharm | crate::interact::PickupKind::CorruptedCharm),
                    Some("corrupted") => matches!(pickup.kind, crate::interact::PickupKind::CorruptedCharm),
                    Some(index) if index.parse::<u32>().is_ok() => pickup.index == index.parse::<u32>().unwrap(),
                    _ => true,
                }).map(|(pt, _)| pt.translation).min_by(|a, b| a.distance(t.translation).total_cmp(&b.distance(t.translation)))
            } else if cmd[0] == "body" {
                npc_ents.iter().filter(|(_, n, _)| n.is_down()).map(|(_, _, nt)| nt.translation - Vec3::Y * 0.75)
                    .min_by(|a, b| a.distance(t.translation).total_cmp(&b.distance(t.translation)))
            } else if cmd[0] == "use" {
                usables.iter().map(|ut| ut.translation).min_by(|a, b| a.distance(t.translation).total_cmp(&b.distance(t.translation)))
            } else {
                doors.iter().map(|g| g.translation() + Vec3::Y).min_by(|a, b| a.distance(t.translation).total_cmp(&b.distance(t.translation)))
            };
            if let Some(tp) = target {
                let dir = (t.translation - tp).with_y(0.0).normalize_or(Vec3::Z);
                t.translation = tp + dir * 1.3 + Vec3::Y * 0.6;
                let to = tp - (t.translation + Vec3::Y * 0.7);
                p.yaw = (-to.x).atan2(-to.z);
                p.pitch = (to.y / to.length()).asin();
                p.noclip = true;
                info!("script: near {} at {tp:.1}", cmd[0]);
            }
        }
        "shot" => {
            let name = cmd.get(1).cloned().unwrap_or_else(|| format!("s{}", script.idx));
            let _ = std::fs::create_dir_all(&script.dir);
            let path = format!("{}/{}.png", script.dir, name);
            info!("script: screenshot {path}");
            commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
            script.timer = 0.2;
        }
        "pos" => info!("script: at {:.2}{} v {:.2}{}{} eye {:.2}", t.translation, if p.crawl { " crawling" } else if p.crouched { " crouched" } else { "" }, p.velocity, if p.grounded { " ground" } else { "" }, if p.locked { " locked" } else { "" }, p.eye_height),
        "log" => {
            let fps = diag
                .get(&bevy::diagnostic::FrameTimeDiagnosticsPlugin::FPS)
                .and_then(|d| d.smoothed())
                .unwrap_or(0.0);
            let ms = diag
                .get(&bevy::diagnostic::FrameTimeDiagnosticsPlugin::FRAME_TIME)
                .and_then(|d| d.smoothed())
                .unwrap_or(0.0);
            info!("script: fps {fps:.0} frame {ms:.2} ms");
            // render passes (`DH_RENDER_DIAG`), costliest first
            let mut passes: Vec<(String, f64)> = diag
                .iter()
                .filter(|d| d.path().as_str().starts_with("render/") && d.path().as_str().contains("elapsed"))
                .filter_map(|d| Some((d.path().as_str().to_string(), d.smoothed()?)))
                .collect();
            passes.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (path, v) in passes.iter().take(24) {
                info!("script: {path} {v:.3}");
            }
            info!(
                "script: player pos {:.2} grounded {} locked {} vel {:.2} hp {:.0}/{:.0} mana {:.0}/{:.0} kills {} ko {} dead {}",
                t.translation, p.grounded, p.locked, p.velocity, stats.health, stats.max_health, stats.mana, stats.max_mana, stats.kills, stats.knockouts, stats.dead
            );
            info!("script: runes {} coins {} powers {:?} charms {:?} items {:?} chapter {:?} elixirs {}/{}", stats.runes, stats.coins, stats.powers, stats.charms_owned, stats.items, stats.chapter, stats.health_elixirs, stats.mana_elixirs);
            commands.queue(|w: &mut World| {
                let c = w.resource::<crate::script_world::Cinematic>();
                let (on, hold, since) = (c.on, c.held.walk, c.since);
                let carry = w.resource::<crate::carry::Carry>().body.is_some();
                let climb = w.resource::<crate::climb::Climb>().on;
                info!("script: cinematic on {on} hold {hold} since {since:.1} carry {carry} climb {climb:?}");
            });
            info!("script: focus {:?}", focus.2);
            if let Some((pk, pt)) = pockets.iter().min_by(|a, b| a.1.translation.distance(t.translation).total_cmp(&b.1.translation.distance(t.translation))) {
                let owner = npc_ents.get(pk.npc).ok().map(|(_, n, nt)| (format!("{:?}", n.alert), nt.translation));
                info!("script: nearest pocket at {:.2} d {:.2} owner {:?}", pt.translation, pt.translation.distance(t.translation), owner);
            }
            if let Some(vm) = vm.as_ref() {
                info!("script: objectives {:?} targets {:?}", vm.objectives, vm.task_targets.iter().map(|(k, v)| (k.rsplit('.').next().unwrap_or(k).to_string(), v.1.clone(), vm.tasks.get(k).copied(), vm.task_vanish.get(k).copied().unwrap_or(0))).collect::<Vec<_>>());
                info!("script: objective states {:?}, journal rows {:?}", vm.objectives.iter().map(|o| (o.rsplit('.').next().unwrap_or(o).to_string(), vm.tasks.get(o).copied())).collect::<Vec<_>>(), crate::jview::objective_rows(Some(vm), false).iter().map(|r| r.text.clone()).collect::<Vec<_>>());
            }
            for (tp, tt) in &traps {
                if tt.translation.distance(t.translation) < 30.0 {
                    info!("script: trap {} d {:.1}", tp.describe(), tt.translation.distance(t.translation));
                }
            }
            if let Some((k, g)) = krusts.iter().min_by(|a, b| a.1.translation().distance(t.translation).total_cmp(&b.1.translation().distance(t.translation))) {
                info!("script: nearest krust d {:.1}: {}", g.translation().distance(t.translation), k.describe());
            }
            if let Some(h) = possession.host {
                info!("script: possessing {h} for {:.1} s, body {:?}", possession.left, possession.body);
            }
            if let Some((f, ft)) = fish.iter().min_by(|a, b| a.1.translation.distance(t.translation).total_cmp(&b.1.translation.distance(t.translation))) {
                info!("script: nearest fish d {:.1} at {:.2} heading {:.2}: {}", ft.translation.distance(t.translation), ft.translation, ft.rotation * Vec3::NEG_Z, f.describe());
            }
            if swim.swimming() || swim.under.is_some() || swim.breath < swim.max {
                info!("script: swimming {} surface {:.2} under {} breath {:.1}/{:.0}", swim.swimming(), swim.surface, swim.under.is_some(), swim.breath, swim.max);
            }
            let mut list: Vec<_> = npcs.iter().map(|(n, nt, _)| (nt.translation.distance(t.translation), n, nt.translation)).collect();
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
            let shown = std::env::var("DH_NPC_LIST").ok().and_then(|v| v.parse().ok()).unwrap_or(4);
            for (d, n, pos) in list.iter().take(shown) {
                info!(
                    "script:   npc {} d={:.1} pos={:.1} mode={:?} alert={:?} aware={:.2} hp={:.0} sees={} down={:.2} enemy={} open={:?} pawn={}",
                    n.name, d, pos, n.mode, n.alert, n.awareness, n.health, n.sees_player, n.down_t, n.enemy, n.open, n.pawn
                );
            }
        }
        "census" => {
            // NPC health check: modes, and anyone far from home height (fell through / floating)
            let mut modes = std::collections::BTreeMap::new();
            let mut odd = 0;
            let (mut pathing, mut straight) = (0, 0);
            for (n, nt, u) in &npcs {
                *modes.entry(format!("{:?}", n.mode)).or_insert(0) += 1;
                if let (Some(tg), true) = (n.target, std::env::var("DH_NAV_LOG").is_ok()) {
                    let next = n.nav.points.get(n.nav.next).copied();
                    info!(
                        "script:   nav {} {:?} at {:.1} target {:.1} path {} next {:?} vel {:.2}",
                        n.name,
                        n.mode,
                        nt.translation,
                        tg,
                        n.nav.points.len(),
                        next.map(|p| (p * 10.0).round() / 10.0),
                        n.velocity.with_y(0.0).length()
                    );
                }
                if n.target.is_some() {
                    if n.nav.points.len() > 1 {
                        pathing += 1;
                    } else {
                        straight += 1;
                    }
                }
                if let Some(u) = u {
                    info!("script:   npc {} ({}) at {:.1}: {}", n.name, n.pawn, nt.translation, u.label);
                }
                // (those bent time passes by: where they are, what they do)
                if n.out_of_bend {
                    info!("script:   out of bent time {} ({}) at {:.1} {:?} {:?}", n.name, n.pawn, nt.translation, n.mode, n.alert);
                }
                if (nt.translation.y - n.home.y).abs() > 6.0 {
                    odd += 1;
                    info!("script:   npc {} at {:.1} far from home {:.1} mode {:?}", n.name, nt.translation, n.home, n.mode);
                }
            }
            info!("script: census {modes:?} off-height {odd} paths {pathing} straight {straight}");
        }
        "poses" => {
            // (tests) poses [D]: the characters within D m (40) left unposed: no animator, one
            // frozen, or one playing nothing (a bind pose on screen)
            let reach = f(1).max(0.0);
            let reach = if reach > 0.0 { reach } else { 40.0 };
            let at = t.translation;
            commands.queue(move |w: &mut World| {
                let mut q = w.query::<(&Npc, &Transform, Option<&crate::anim::Animator>, Has<crate::npc::ScriptedAnim>)>();
                let (mut ok, mut bad) = (0, 0);
                for (n, nt, a, scripted) in q.iter(w) {
                    if nt.translation.distance(at) > reach || n.mode == crate::npc::Mode::Dead && n.corpse && a.is_none() {
                        continue;
                    }
                    let why = match a {
                        None => Some("no animator".to_string()),
                        // (beyond 80 m the characters stop posing, as they should)
                        Some(a) if a.frozen && !n.is_down() && nt.translation.distance(at) < 80.0 => Some("frozen".to_string()),
                        Some(a) if a.current().is_none() => Some("playing nothing".to_string()),
                        _ => None,
                    };
                    match why {
                        Some(why) => {
                            bad += 1;
                            info!("script: unposed {} ({}) at {:.1}: {why} (scripted {scripted}, mode {:?})", n.name, n.pawn, nt.translation, n.mode);
                        }
                        None => ok += 1,
                    }
                }
                info!("script: poses: {ok} posed, {bad} unposed within {reach} m");
            });
        }
        "exit" => {
            exit.write(AppExit::Success);
        }
        other => warn!("script: unknown command {other}"),
    }
}
