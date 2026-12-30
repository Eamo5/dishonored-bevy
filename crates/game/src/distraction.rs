//! Characters stopping on their rounds (`DisNPCDistractor` and its
//! `DisNPCDistractionComponent`): a calm patroller passing within a distractor's range (on one
//! of its routes, when it isn't cooling down) may stop and play its scene, the original's
//! "soiree" (`DistractionSoiree.*`: scavenging the ground, leaning on a railing, a smoke) -
//! its character group's animations, the "Loop" section repeated the distractor's count
//! (`InterpTrackSoireeControl` pins), turning to face its marks, its sounds - then go on. The
//! level scripts hear of it (`DisSeqEvent_Distracted` Start / End, with the pawn). Anything
//! that alarms the character breaks it off.

use crate::anim::Animator;
use crate::audio::PostEvent;
use crate::interact::Interaction;
use crate::level::{LevelInfo, GROUP_SIGHT};
use crate::matinee::{play_group, RootWalk};
use crate::npc::{Alert, Kind, Mode, Npc, NpcAnim, SceneLook, ScriptedAnim};
use crate::player::Player;
use crate::GameState;
use bevy::prelude::*;
use bevy_rapier3d::prelude::*;
use dhcook::format::{KMatinee, KTrack};
use std::collections::{HashMap, HashSet};

pub struct DistractionPlugin;

impl Plugin for DistractionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Distractions>()
            .init_resource::<ScriptDistractions>()
            .add_systems(OnEnter(GameState::InGame), |mut d: ResMut<Distractions>, mut s: ResMut<ScriptDistractions>| {
                *d = Distractions::default();
                s.0.clear();
            })
            .add_systems(Update, distract.run_if(in_state(GameState::InGame)));
    }
}

/// How far above a distractor's place a passer-by's look goes (m: its head's height over the
/// floor the distractor stands on, our reading).
const LOOK_HEIGHT: f32 = 1.6;

/// How far above its place a distractor is looked for past what stands about (m: our reading of
/// its bounds' middle).
const LOS_HEIGHT: f32 = 1.0;

/// How long a character is drawn by nothing after a stop or a look (s: its pawn tweak's
/// `m_fDistractionCooldownTime`, 5 in all of them).
const TIRED: f32 = 5.0;

/// Each distractor's wait before it draws anyone again, how long till it tries those about it
/// again, the passers-by already given their chance at one (until they leave its range), and
/// those drawn a moment ago.
#[derive(Resource, Default)]
struct Distractions {
    cool: Vec<f32>,
    pulse: Vec<f32>,
    near: HashSet<(Entity, usize)>,
    tired: HashMap<Entity, f32>,
    /// those who can't see one from where they are, till they are looked at again (s,
    /// `m_fDistractionLOSCheckPeriod`)
    hidden: HashMap<(Entity, usize), f32>,
}

/// Whether a distractor draws characters of this lineage (`m_DistractablePawnTweaks`,
/// `m_NonDistractablePawnTweaks`).
fn draws(d: &dhcook::format::Distractor, lineage: &[String]) -> bool {
    let has = |l: &[String]| l.iter().any(|w| lineage.iter().any(|t| t.eq_ignore_ascii_case(w)));
    (d.only.is_empty() || has(&d.only)) && !has(&d.not)
}

/// The level scripts sending characters (spawners) to distractors (`scene.distractors`)
/// (`DisSeqAct_AIStartDistraction`, 0x00b63ed0: the distractor's animate message, its
/// cooldown and chance ignored), as roshan's r614/blink research found.
#[derive(Resource, Default)]
pub struct ScriptDistractions(pub Vec<(u32, usize)>);

/// A character playing a distractor's scene.
#[derive(Component)]
pub struct Distracted {
    pub(crate) d: usize,
    t: f32,
    /// the animation key playing
    key: Option<usize>,
    /// sections still to repeat (pin, times)
    repeats: Vec<(String, u32)>,
    /// where it stood when the scene began (it settles onto the spot)
    from: Vec3,
    settle: f32,
    /// still walking there (for so long), and its home before
    walking: Option<f32>,
    home_was: Vec3,
    /// sent by the scripts (it walks there however far)
    sent: bool,
    /// the scripts play its scene too: its sounds are theirs
    scripted: bool,
    /// its clips' roots walking it from the spot (to the railing, to the wall), so far: how far, and
    /// turned how much
    walk: RootWalk,
    gone: Vec3,
    turned: f32,
}

/// The character group of a scene (its `DistractedPawn`; else the first with animations).
fn pawn_group(m: &KMatinee) -> Option<usize> {
    m.groups
        .iter()
        .position(|g| g.name.eq_ignore_ascii_case("DistractedPawn"))
        .or_else(|| m.groups.iter().position(|g| g.tracks.iter().any(|t| matches!(t, KTrack::Anim(_)))))
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn distract(
    mut commands: Commands,
    time: Res<Time>,
    level: Option<Res<LevelInfo>>,
    mut st: ResMut<Distractions>,
    mut sent: ResMut<ScriptDistractions>,
    mut npcs: Query<(Entity, &mut Npc, &mut Transform, &mut Animator, Option<&mut Distracted>, Has<ScriptedAnim>)>,
    player: Query<&Transform, (With<Player>, Without<Npc>)>,
    mut used: MessageWriter<Interaction>,
    mut sfx: MessageWriter<PostEvent>,
    (mut vm, looks): (Option<ResMut<crate::kismet::Vm>>, Query<(&NpcAnim, Has<SceneLook>)>),
    rapier: ReadRapierContext,
) {
    let Some(level) = level else { return };
    let scene = &level.scene;
    // (`DH_NO_DISTRACT`: none, for comparison)
    if scene.distractors.is_empty() || std::env::var("DH_NO_DISTRACT").is_ok() {
        sent.0.clear();
        return;
    }
    let dt = time.delta_secs();
    if st.cool.len() != scene.distractors.len() {
        st.cool = vec![0.0; scene.distractors.len()];
        st.pulse = scene.distractors.iter().map(|d| d.pulse.unwrap_or(0.0)).collect();
    }
    for c in st.cool.iter_mut() {
        *c -= dt;
    }
    st.tired.retain(|_, t| {
        *t -= dt;
        *t > 0.0
    });
    st.hidden.retain(|_, t| {
        *t -= dt;
        *t > 0.0
    });
    // (one with someone at it, or on the way, draws no other: 0x00B842F0)
    let taken: HashSet<usize> = npcs.iter().filter_map(|n| n.4.map(|d| d.d)).collect();
    let pulsing: Vec<bool> = scene
        .distractors
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let Some(every) = d.pulse.filter(|_| st.cool[i] <= 0.0 && !taken.contains(&i)) else { return false };
            st.pulse[i] -= dt;
            let now = st.pulse[i] <= 0.0;
            if now {
                st.pulse[i] = every;
            }
            now
        })
        .collect();
    let ctx = rapier.single().ok();
    let walls = QueryFilter::default().exclude_sensors().groups(CollisionGroups::new(Group::ALL, GROUP_SIGHT));
    let ppos = player.single().map(|t| t.translation).ok();
    let matinees = &scene.kismet.matinees;
    // ---- sent by the scripts: whatever it was doing (but fighting), it goes and plays it
    let mut just_sent = HashSet::new();
    for (spawner, di) in std::mem::take(&mut sent.0) {
        let Some(d) = scene.distractors.get(di) else { continue };
        for (e, mut npc, tf, _, distracted, _) in &mut npcs {
            if npc.spawner != spawner || npc.is_down() || npc.mode == Mode::Combat {
                continue;
            }
            let pos = tf.translation;
            let mut home_was = npc.home;
            if let Some(was) = distracted {
                home_was = was.home_was;
                commands.entity(e).try_remove::<ScriptedAnim>();
                if was.walking.is_none() {
                    used.write(Interaction::Distracted { distractor: scene.distractors[was.d].name.clone(), at: Vec3::from(scene.distractors[was.d].position), spawner, out: "Distracted End" });
                }
            }
            st.cool[di] = d.cooldown;
            let repeats = d.loops.iter().map(|(pin, lo, hi)| (pin.clone(), (lo + (rand::random::<f32>() * (hi - lo + 1) as f32) as u32).min(*hi).saturating_sub(1))).collect();
            // (from anywhere: the spot on the distractor's own floor)
            npc.home = Vec3::from(d.position);
            npc.exact = true;
            npc.set_mode(Mode::Idle);
            commands.entity(e).try_insert(Distracted { d: di, t: 0.0, key: None, repeats, from: pos, settle: 0.0, walking: Some(0.0), home_was, sent: true, scripted: false, walk: default(), gone: Vec3::ZERO, turned: 0.0 });
            just_sent.insert(e);
            if std::env::var("DH_DISTRACT_LOG").is_ok() {
                info!("distraction: {} sent to {} from {pos:.2}", npc.name, d.name);
            }
        }
    }
    for (e, mut npc, mut tf, mut animator, distracted, scripted) in &mut npcs {
        if just_sent.contains(&e) {
            continue;
        }
        // ---- playing a scene
        if let Some(mut dz) = distracted {
            let d = &scene.distractors[dz.d];
            let m = d.matinee.and_then(|i| matinees.get(i as usize));
            let group = m.and_then(|m| pawn_group(m).map(|g| &m.groups[g]));
            let length = m.map(|m| m.length).unwrap_or(4.0);
            // (or sent somewhere by the scripts)
            let alarmed = npc.is_down() || npc.alert != Alert::Unaware || npc.mode == Mode::Combat || npc.go.is_some();
            let walked_off = dz.walking.is_some_and(|w| w > if dz.sent { 60.0 } else { 30.0 });
            if alarmed || dz.t >= length || group.is_none() || walked_off {
                commands.entity(e).try_remove::<(Distracted, ScriptedAnim)>();
                if dz.walking.is_some() && std::env::var("DH_DISTRACT_LOG").is_ok() {
                    info!("distraction: {} gives up {} after {:.1} s at {:.2} (alarmed {alarmed}, {:?}, {:?})", npc.name, d.name, dz.walking.unwrap_or(0.0), tf.translation, npc.alert, npc.mode);
                }
                if looks.get(e).is_ok_and(|l| l.1) {
                    commands.entity(e).try_remove::<SceneLook>();
                }
                // (its wait runs from its end: every word to the scripts sets it, 0x00B79B80)
                st.cool[dz.d] = d.cooldown;
                st.tired.insert(e, TIRED);
                // back to its rounds
                npc.exact = false;
                npc.home = dz.home_was;
                if !alarmed && npc.patrol.on {
                    npc.set_mode(Mode::Patrol);
                }
                // (End: the scene's end or the distracted state's exit, once there:
                // 0x00b844f0 / 0x00b84810)
                if dz.walking.is_none() {
                    used.write(Interaction::Distracted { distractor: d.name.clone(), at: Vec3::from(d.position), spawner: npc.spawner, out: "Distracted End" });
                }
                continue;
            }
            // walking there first (its "home" for now)
            if let Some(w) = dz.walking {
                let spot = Vec3::from(d.position);
                // (right at it, or stopped by what stands about it: a table, a rail)
                let off = (spot.xz() - tf.translation.xz()).length();
                let stuck = w > 2.0 && off < 1.0 && npc.velocity.with_y(0.0).length() < 0.15;
                if off > 0.35 && !stuck || !npc.grounded && w < 2.0 {
                    dz.walking = Some(w + dt);
                    continue;
                }
                dz.walking = None;
                npc.exact = false;
                dz.from = tf.translation;
                dz.scripted = vm.as_ref().is_some_and(|vm| vm.plays_distraction(&d.name, Vec3::from(d.position)));
                commands.entity(e).try_insert(ScriptedAnim);
                // (Start: on arriving, 0x00b84d60 -> 0x00b84750 / 0x00b84670)
                used.write(Interaction::Distracted { distractor: d.name.clone(), at: Vec3::from(d.position), spawner: npc.spawner, out: "Distracted Start" });
                // its word on what it stops at as it starts (`DDH_DISTRACT_ANIMATE_STARTANIM`:
                // "Look at this...", 123 voices, 1,569 lines, none said before)
                npc.bark_req = (npc.bark_req.0.wrapping_add(1), "DISTRACT_ANIMATE_STARTANIM");
                if std::env::var("DH_DISTRACT_LOG").is_ok() {
                    info!("distraction: {} at {} arrives at {:.2} after {w:.1} s", npc.name, d.name, tf.translation);
                }
            }
            let group = group.unwrap();
            if std::env::var("DH_DISTRACT_TRACE").is_ok() && dz.t < 0.5 {
                info!("distraction trace: {e} {} y {:.3} from {:.3} t {:.3} settle {:.2} dt {:.4}", npc.name, tf.translation.y, dz.from.y, dz.t, dz.settle, dt);
            }
            let prev = dz.t;
            dz.t += dt;
            // its sections repeat
            for tr in &group.tracks {
                if let KTrack::Pins(pins) = tr {
                    for (s, len, pin) in pins {
                        let end = s + len;
                        if prev < end && dz.t >= end && *len > 0.05 {
                            if let Some(r) = dz.repeats.iter_mut().find(|r| r.0.eq_ignore_ascii_case(pin)).filter(|r| r.1 > 0) {
                                r.1 -= 1;
                                dz.t -= len;
                                dz.key = None;
                            }
                        }
                    }
                }
            }
            let t = dz.t;
            if let Some(vm) = &mut vm {
                vm.leads.insert(npc.spawner, t);
            }
            // onto the spot, facing the way the scene wants
            dz.settle = (dz.settle + dt / 0.4).min(1.0);
            let spot = Vec3::new(d.position[0], tf.translation.y, d.position[2]);
            tf.translation = dz.from.lerp(spot, dz.settle) + dz.gone;
            let mut face = d.yaw;
            let target = |to: &str| if to.eq_ignore_ascii_case("Player") { ppos } else { d.marks.iter().find(|mk| mk.0.eq_ignore_ascii_case(to)).map(|mk| Vec3::from(mk.1)) };
            let (stand, looking) = looks.get(e).map_or((None, false), |(a, l)| (a.stand_clip(&animator), l));
            dz.key = play_group(group, t, &mut animator, dz.key, stand);
            // (its head to what the scene has it look at, easing in and out over the key)
            let look = crate::matinee::look_now(group, t);
            if let Some((at, (start, len, to, part, speed))) = look.and_then(|k| target(k.2).map(|at| (at, k))) {
                let weight = ((t - start) / 0.4).min((start + len - t) / 0.4).clamp(0.0, 1.0);
                let who = to.eq_ignore_ascii_case("Player").then_some(SceneLook::CORVO);
                commands.entity(e).try_insert(SceneLook { target: at, who, weight, part, speed });
            } else if looking {
                commands.entity(e).try_remove::<SceneLook>();
            }
            for tr in &group.tracks {
                match tr {
                    KTrack::FaceTo(keys) => {
                        if let Some(k) = keys.iter().rev().find(|k| t >= k.0 && t <= k.0 + k.1.max(0.1)) {
                            if let Some(at) = target(&k.2) {
                                let to = (at - tf.translation).with_y(0.0);
                                if to.length() > 0.05 {
                                    face = (-to.x).atan2(-to.z);
                                }
                            }
                        }
                    }
                    KTrack::Sound(keys) if !dz.scripted => {
                        for (kt, ev) in keys {
                            if prev < *kt && t >= *kt {
                                sfx.write(PostEvent::named(ev, Some(tf.translation)));
                            }
                        }
                    }
                    _ => {}
                }
            }
            // (its clips' roots walk it from there, the way it is to face)
            let ahead = face + dz.turned;
            let (go, turn) = dz.walk.step(group, t, &animator.lib.clone(), ahead);
            dz.gone += go;
            dz.turned += turn;
            tf.translation += go;
            npc.yaw += turn;
            let face = face + dz.turned;
            let diff = (face - npc.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            npc.yaw += diff * (dt * 6.0).min(1.0);
            tf.rotation = Quat::from_rotation_y(npc.yaw);
            if t.fract() < dt && std::env::var("DH_DISTRACT_LOG").is_ok() {
                info!("distraction: {} {t:.1} s into {}, {:.2} m and {:.0} degrees by its roots, at {:.2}", npc.name, d.name, dz.gone.length(), dz.turned.to_degrees(), tf.translation);
            }
            continue;
        }
        // ---- passing by
        if scripted || npc.is_down() || npc.go.is_some() || npc.mode != Mode::Patrol || npc.kind == Kind::Story || npc.alert == Alert::Combat {
            continue;
        }
        let route = npc.patrol.route.and_then(|r| scene.routes.get(r)).map(|r| r.name.as_str());
        let pos = tf.translation;
        for (di, d) in scene.distractors.iter().enumerate() {
            let at = Vec3::from(d.position);
            let flat = (at.xz() - pos.xz()).length();
            let reach = d.range.max(1.0) + 0.3;
            if flat > reach + 1.5 || (at.y - pos.y).abs() > 2.5 {
                st.near.remove(&(e, di));
                continue;
            }
            if flat > reach || st.hidden.contains_key(&(e, di)) || !st.near.insert((e, di)) && !pulsing[di] {
                continue;
            }
            if std::env::var("DH_DISTRACT_LOG").is_ok() {
                info!("distraction: {} ({:?}, route {:?}) comes within reach of {} (cooling {:.0} s)", npc.name, npc.alert, route, d.name, st.cool[di].max(0.0));
            }
            if !d.routes.is_empty() && !route.is_some_and(|r| d.routes.iter().any(|x| x == r)) {
                continue;
            }
            let lineage = npc.npc_type.and_then(|t| scene.npc_types.get(t as usize)).map(|t| t.lineage.as_slice()).unwrap_or(&[]);
            if !draws(d, lineage) || st.cool[di] > 0.0 || taken.contains(&di) || st.tired.contains_key(&e) {
                continue;
            }
            // (and only one it can see: `m_bRequireLOS`, 0x00B81010)
            if d.los {
                let (eye, to) = (pos + Vec3::Y * LOOK_HEIGHT, at + Vec3::Y * LOS_HEIGHT);
                let way = to - eye;
                if ctx.as_ref().is_some_and(|c| c.cast_ray(eye, way.normalize_or_zero(), (way.length() - 0.3).max(0.0), true, walls).is_some()) {
                    // (its chance not spent: once it sees it)
                    st.near.remove(&(e, di));
                    st.hidden.insert((e, di), 1.0);
                    continue;
                }
            }
            let calm = npc.alert == Alert::Unaware;
            let (chance, look) = if calm { (d.chance, d.look) } else { (d.chance_wary, d.look_wary) };
            // (DH_DISTRACT_LOOK, tests: every passer-by looks rather than stops)
            let (chance, look) = if std::env::var_os("DH_DISTRACT_LOOK").is_some() { (0.0, 1.0) } else { (chance, look) };
            // only those whose kind has the scene's animations (the guards' scenes aren't the
            // weepers')
            let fits = d.matinee.and_then(|i| matinees.get(i as usize)).is_some_and(|m| {
                pawn_group(m).is_some_and(|g| m.groups[g].tracks.iter().any(|t| matches!(t, KTrack::Anim(k) if !k.is_empty() && k.iter().all(|k| animator.lib.find(&k.1).is_some()))))
            });
            // one roll between stopping and looking (0x00b83bb0, as roshan's r614/blink research
            // decoded it: the two chances over their sum where it passes 1)
            let roll = rand::random::<f32>() * (chance + look).max(1.0);
            if roll >= chance {
                // it may look at it as it goes by (`m_fChanceToLook`: the prison's guards
                // glancing into the cells, Boyle's guests at the art; for its
                // `m_DistractionTime`, else while near, as long as it lies within 90 degrees of its
                // way): the scripts hear "Distracted Looked At start"; before, none looked
                if roll < chance + look {
                    st.cool[di] = d.cooldown;
                    st.tired.insert(e, TIRED);
                    let left = if d.time[1] > 0.0 { d.time[0] + rand::random::<f32>() * (d.time[1] - d.time[0]) } else { -1000.0 };
                    commands.entity(e).try_insert(crate::npc::LookAtSpot { at: at + Vec3::Y * LOOK_HEIGHT, left, reach: reach + 1.5 });
                    used.write(Interaction::Distracted { distractor: d.name.clone(), at, spawner: npc.spawner, out: "Distracted Looked At start" });
                    if std::env::var("DH_DISTRACT_LOG").is_ok() {
                        info!("distraction: {} looks at {} ({:.1} m) for {left:.1} s", npc.name, d.name, flat);
                    }
                }
                continue;
            }
            if !fits {
                continue;
            }
            st.cool[di] = d.cooldown;
            let repeats = d.loops.iter().map(|(pin, lo, hi)| (pin.clone(), (lo + (rand::random::<f32>() * (hi - lo + 1) as f32) as u32).min(*hi).saturating_sub(1))).collect();
            // it walks to the spot (unless there), then plays the scene
            let home_was = npc.home;
            npc.home = Vec3::new(at.x, pos.y, at.z);
            npc.exact = true;
            npc.set_mode(Mode::Idle);
            commands.entity(e).try_insert(Distracted { d: di, t: 0.0, key: None, repeats, from: pos, settle: 0.0, walking: Some(0.0), home_was, sent: false, scripted: false, walk: default(), gone: Vec3::ZERO, turned: 0.0 });
            if std::env::var("DH_DISTRACT_LOG").is_ok() {
                info!("distraction: {} stops at {} ({:.1} m) from {pos:.2}, the spot {at:.2}", npc.name, d.name, flat);
            }
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_distractor_draws_the_kinds_it_names() {
        let who = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let d = dhcook::format::Distractor { only: who(&["Pwn_CityGuard"]), not: who(&["Pwn_Officer"]), ..default() };
        assert!(draws(&d, &who(&["Pwn_CityGuard_Tall", "Pwn_CityGuard"])), "by what it falls back on");
        assert!(!draws(&d, &who(&["Pwn_Maid"])));
        assert!(!draws(&d, &who(&["Pwn_Officer", "Pwn_CityGuard"])));
        assert!(draws(&default(), &who(&["Pwn_Maid"])), "none named: any");
    }
}
