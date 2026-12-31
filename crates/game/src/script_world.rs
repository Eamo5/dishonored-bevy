//! What the level scripts do to the characters and the world beyond moving and showing things:
//! patrols (`DisSeqAct_AISetPatrol`), senses (`DisSeqAct_AISetSenses`), who is hostile to
//! Corvo (`DisSeqAct_SetDisposition`), who can't die yet (`DisSeqAct_LimitPawnMinHealth`),
//! collision (`SeqAct_ChangeCollision`), the security devices (`DisSeqAct_WallofLightControl`,
//! `DisSeqAct_AlarmBell`, `DisSeqAct_PlugWhaleOilBattery`), what they hand Corvo
//! (`DisSeqAct_GivePickup`) and the mission's failure (`DisSeqAct_GameOver`).

use crate::gameplay::PlayerStats;
use crate::kismet::{Val, Vm};
use crate::level::{InstanceCollider, LevelInfo, LevelInstance};
use crate::npc::{FromSpawner, Mode, Npc};
use crate::GameState;
use bevy::prelude::*;
use bevy_rapier3d::prelude::ColliderDisabled;
use dhcook::format::KVal;

pub struct ScriptWorldPlugin;

impl Plugin for ScriptWorldPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Cinematic>()
            .init_resource::<ScriptedShots>()
            .init_resource::<SpawnerOverrides>()
            .add_systems(OnEnter(GameState::InGame), |mut o: ResMut<SpawnerOverrides>| *o = SpawnerOverrides::default())
            .add_systems(OnEnter(GameState::InGame), |mut c: ResMut<Cinematic>| *c = Cinematic::default())
            .init_resource::<crate::kismet::ScriptSwitches>()
            .add_systems(Update, went.after(crate::npc::npc_brain).run_if(in_state(GameState::InGame)))
        .add_systems(PreUpdate, mute_buttons.after(crate::bindings::update_acts))
        .add_systems(Update, (apply_ai_fx.after(crate::kismet::apply_effects), apply_overrides, follow_and_sense, track_targets, cinematic_hud, scripted_shots, script_time, vanish_unseen, player_track, behaviors, beg, script_blasts, npc_materials).chain().run_if(in_state(GameState::InGame)))
            .add_systems(Update, (sync_switches, scripted_severs, scripted_heads, script_traces, spawn_props, foreground_npcs, ride_triggers).after(crate::kismet::apply_effects).run_if(in_state(GameState::InGame)));
    }
}

/// The scripts' requests for the characters and the world.
#[derive(Clone, Debug)]
pub enum AiFx {
    /// the targets' bodies turn to ash when they die (`DisSeqAct_BodyShadowKill`)
    AshOnDeath { targets: Vec<Val> },
    /// the targets' brain flags (`DisSeqAct_AISetBrainFlags`): set (0), cleared (1) or toggled
    BrainFlags { targets: Vec<Val>, flags: Vec<u8>, input: u8 },
    /// a simple behaviour (`DisSeqAct_AIDoSimpleBehaviors`): beg on the knees, or panic;
    /// started or aborted
    /// (before `to`)
    Simple { targets: Vec<Val>, to: Vec<Val>, panic: bool, start: bool },
    /// a pickup made and put in a character's pocket (`DisSeqAct_SpawnStealable`)
    SpawnStealable { pickup: u32, targets: Vec<Val> },
    /// patrol (from a nav point or route actor), or stop
    Patrol { targets: Vec<Val>, start: Option<u32>, stop: bool },
    Senses { targets: Vec<Val>, blind: bool, deaf: bool, numb: bool },
    /// the targets' stance toward the recipients (and theirs back, reciprocated): set (0),
    /// cleared (1), all of the targets' cleared (2)
    Disposition { targets: Vec<Val>, recipients: Vec<Val>, input: u8, hostile: bool, reciprocate: bool },
    MinHealth { targets: Vec<Val>, min: f32 },
    /// characters whose deaths go unnoticed (`DisSeqAct_SetIgnoreDeath`): by everyone, or by
    /// the ignorers given ("Optional Ignorer")
    IgnoreDeath { targets: Vec<Val>, ignorers: Vec<Val> },
    /// (the `ECollisionType`)
    Collision { targets: Vec<Val>, kind: String },
    /// off (0), on (1), toggle (2), switch polarity (3)
    Wall { targets: Vec<Val>, cmd: usize },
    Bell { targets: Vec<Val>, on: bool },
    Plug { receptacles: Vec<Val>, plug: bool },
    /// the giving op (its cooked pickup)
    GivePickup(u32),
    /// a noise at a place (or its maker), heard so far, in alarm or not
    Noise { maker: Vec<Val>, at: Vec<Val>, loudness: String, radius: Option<f32>, kind: crate::gameplay::NoiseKind },
    /// go and look at something (`DisSeqAct_AIStartDistraction`)
    Distract { targets: Vec<Val>, to: Vec<Val> },
    /// suspicious (true) or calm
    Suspicion { targets: Vec<Val>, suspecting: bool },
    Search { targets: Vec<Val>, around: Vec<Val>, abort: bool },
    /// stand guard at a place (or go back to patrolling)
    Guard { targets: Vec<Val>, home: Vec<Val>, stop: bool, radius: f32 },
    /// Whalers' Teleport Spell to a place (`DisSeqAct_NPCDoTeleportSpell`), nowhere for so long on
    /// the way (`m_fReappearanceDelay`), and the op told how it went; called off
    /// (`spot`: a spawner named is a place, not its character; `unbent`: whatever slows the world)
    Teleport { op: u32, targets: Vec<Val>, to: Vec<Val>, spot: bool, delay: f32, set_home: bool, unbent: bool },
    StopTeleport { op: u32 },
    /// the targets' attention to someone (nobody given: anyone) forgotten, and none paid to them
    /// for so long
    ClearAttention { targets: Vec<Val>, from: Vec<Val>, secs: f32 },
    /// the targets know where someone is (nobody given: Corvo), wherever they are
    Psychic { targets: Vec<Val>, at: Vec<Val>, on: bool },
    Follow { op: u32, targets: Vec<Val>, leader: Vec<Val>, stop: bool },
    /// a level swarm goes to a place (`DisSeqAct_SetRatSwarmCustomBehavior`)
    RatsGo { swarms: Vec<Val>, to: Vec<Val> },
    /// characters shoot at someone (`DisSeqAct_AIShoot`): shots, accuracy
    /// (none: till told to stop), and the op told when they have done
    Shoot { op: u32, shooters: Vec<Val>, target: Vec<Val>, shots: Option<u32>, accuracy: f32 },
    /// those shooting for this op stop
    HoldFire { op: u32 },
    /// a factory's pickup appears (`scene.pickups`, at its spawn point)
    /// a pickup a factory made, and the scripts' actor standing for it (the point it was made at)
    SpawnPickup { pickup: u32, at: Vec3, actor: Option<u32> },
    /// things carried by others (`SeqAct_AttachToActor`): emitters follow a character or a prop
    Attach { targets: Vec<Val>, attachments: Vec<Val>, detach: bool },
    /// cinematic mode on (`Some(on)`) or toggled, holding Corvo, hiding him, between the stripes
    Cinematic { on: Option<bool>, held: Held, hide_player: bool, stripes: bool },
    /// a weapon given to or taken from characters (`DisSeqAct_AddInventoryItem` /
    /// `RemoveInventoryItem`): the item's tweak or class path
    Arm { targets: Vec<Val>, item: String, add: bool },
    /// go somewhere, or to someone (`DisSeqAct_AIGoToActor`): the op told as they get there; looked
    /// for a while if they aren't there yet
    /// (`spot`: where the actor itself is, not its character)
    GoTo { op: u32, who: Vec<u32>, to: Val, run: bool, firm: bool, align: bool, home: bool, track: bool, spot: bool, tries: u16 },
    /// those sent by this op let off
    StopGoing { op: u32 },
    /// go and ring the alarm (`DisSeqAct_AIRingAlarm`), about someone or somewhere
    RingAlarm { targets: Vec<Val>, at: Vec<Val> },
    /// characters follow someone with their eyes (`DisSeqAct_NPCTrackTarget`), or stop; turning to
    /// them where they stand too
    /// (`how`: with what, and how fast: `npc::SceneLook`)
    Track { npcs: Vec<Val>, target: Vec<Val>, on: bool, turn: bool, how: (u8, f32) },
}

/// What a cinematic keeps from Corvo: walking (`bDisableMovement`), looking (`bDisableTurning`), his
/// buttons (`bDisableInput`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub walk: bool,
    pub look: bool,
    pub buttons: bool,
}

/// The scripts' cinematic mode (`SeqAct_ToggleCinematicMode`): the HUD hidden (its mask for it
/// hides all but the stripes, the subtitles and the choice whatever `bHideHUD` says, as roshan's
/// r614/blink research decoded it), Corvo held.
/// (Held four minutes at most, should a script never let go.)
#[derive(Resource, Default)]
pub struct Cinematic {
    pub on: bool,
    pub held: Held,
    /// the picture between the black stripes (not with `m_bHideLetterbox`)
    pub stripes: bool,
    /// Corvo's arms and weapons hidden (`bHidePlayer`)
    pub hide_player: bool,
    pub since: f32,
    /// the player's controls off (SeqAct_ToggleInput), outside any cinematic
    pub input_off: bool,
    /// a scene's director camera has the view (`matinee::cinematic_camera`): the HUD and his
    /// arms away while it does, as a shot through a camera actor shows neither (the epilogue's
    /// tableaux)
    pub director: bool,
    /// a conversation has Corvo (`Vm::holds_player`), for how long, and whether it lets him keep
    /// the body he carries
    pub talk: Option<bool>,
    pub talk_since: f32,
}

impl Cinematic {
    fn live(&self) -> bool {
        self.on && self.since < 240.0
    }
    /// Corvo is in a conversation that holds him (`StatePlayerMasterInDialog`, 0x00A73720): he
    /// stands where he is, with nothing in his hands and all but his eyes kept from him, between
    /// the black stripes, the HUD put away as in a cinematic; no one sets on him.
    /// (Ten minutes at most, should it never let go.)
    pub fn talking(&self) -> bool {
        self.talk.is_some() && self.talk_since < 600.0
    }
    /// No one starts a fight with him.
    pub fn spared(&self) -> bool {
        self.on || self.talking()
    }
    pub fn holds_movement(&self) -> bool {
        self.live() && self.held.walk || self.input_off || self.talking()
    }
    pub fn holds_look(&self) -> bool {
        self.live() && self.held.look || self.input_off
    }
    pub fn mutes_buttons(&self) -> bool {
        self.live() && self.held.buttons || self.talking()
    }
    pub fn hides_hud(&self) -> bool {
        self.director || self.live() || self.talking()
    }
    pub fn striped(&self) -> bool {
        self.live() && self.stripes || self.talking()
    }
    pub fn hides_player(&self) -> bool {
        self.director || self.live() && self.hide_player
    }
}

fn cinematic_hud(time: Res<Time>, mut cine: ResMut<Cinematic>) {
    if cine.on {
        cine.since += time.delta_secs();
    }
    if cine.talk.is_some() {
        cine.talk_since += time.delta_secs();
    }
}

/// A cinematic's `bDisableInput`: Corvo's buttons do nothing (his skipping of it apart).
fn mute_buttons(cine: Res<Cinematic>, mut bind: ResMut<crate::bindings::Bindings>) {
    let mute = cine.mutes_buttons();
    if bind.muted != mute {
        bind.muted = mute;
    }
}

/// A side in the relationships the scripts set: Corvo (and his faction,
/// `Faction_Corvo_Default`), a faction, a spawner's character.
#[derive(Clone, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub enum Party {
    Corvo,
    Faction(String),
    Npc(u32),
}

impl Party {
    /// A faction by its tweak's name (`DisFaction_Defaults.Faction_Guard_Default`).
    pub fn faction(name: &str) -> Party {
        let n = name.rsplit('.').next().unwrap_or(name);
        if dhcook::format::is_player_faction(n) {
            Party::Corvo
        } else {
            Party::Faction(n.to_string())
        }
    }
}

/// What the scripts set on a spawner's characters, kept for those it spawns later (the
/// scripts often set it as the level starts, before anyone is there): senses (blind, deaf,
/// numb), the health they're kept above; and who stands how with whom
/// (`DisSeqAct_SetDisposition`: one side hostile to the other or not, between Corvo,
/// factions and characters, over the factions' own enemies).
#[derive(Resource, Default)]
pub struct SpawnerOverrides {
    pub senses: std::collections::HashMap<u32, (bool, bool, bool)>,
    pub min_health: std::collections::HashMap<u32, f32>,
    pub stance: std::collections::HashMap<(Party, Party), bool>,
    /// those whose deaths go unnoticed, and by whom (their spawners; none: by everyone)
    pub ignored_deaths: std::collections::HashMap<u32, Vec<u32>>,
    /// those Corvo turned against him himself, by what he did (their spawners)
    pub provoked: std::collections::HashSet<u32>,
}

/// The scripts' settings, for a save.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct OverridesSave {
    senses: Vec<(u32, (bool, bool, bool))>,
    min_health: Vec<(u32, f32)>,
    stance: Vec<(Party, Party, bool)>,
    #[serde(default)]
    ignored_deaths: Vec<(u32, Vec<u32>)>,
}

impl SpawnerOverrides {
    pub fn save(&self) -> OverridesSave {
        OverridesSave {
            senses: self.senses.iter().map(|(k, v)| (*k, *v)).collect(),
            min_health: self.min_health.iter().map(|(k, v)| (*k, *v)).collect(),
            stance: self.stance.iter().map(|((a, b), h)| (a.clone(), b.clone(), *h)).collect(),
            ignored_deaths: self.ignored_deaths.iter().map(|(k, v)| (*k, v.clone())).collect(),
        }
    }
    pub fn load(&mut self, s: OverridesSave) {
        self.senses = s.senses.into_iter().collect();
        self.min_health = s.min_health.into_iter().collect();
        self.stance = s.stance.into_iter().map(|(a, b, h)| ((a, b), h)).collect();
        self.ignored_deaths = s.ignored_deaths.into_iter().collect();
    }
    /// Whether the death of a spawner's character goes unnoticed by another (its spawner, if
    /// it has one).
    pub fn death_ignored(&self, dead: u32, by: Option<u32>) -> bool {
        self.ignored_deaths.get(&dead).is_some_and(|who| who.is_empty() || by.is_some_and(|b| who.contains(&b)))
    }
    /// Is a character (its spawner, faction) hostile to another side? Its own stance comes
    /// first, then its faction's, then the faction's enemies (`default`).
    pub fn hostile(&self, spawner: u32, faction: &str, to: &[Party], default: bool) -> bool {
        for a in [Party::Npc(spawner), Party::faction(faction)] {
            for b in to {
                if let Some(h) = self.stance.get(&(a.clone(), b.clone())) {
                    return *h;
                }
            }
        }
        default
    }
    /// ... to Corvo.
    pub fn against_corvo(&self, spawner: u32, faction: &str, default: bool) -> bool {
        self.hostile(spawner, faction, &[Party::Corvo], default)
    }
    /// A character hurt by Corvo fights back (as the original's attacked pawns turn on him).
    pub fn wronged(&mut self, spawner: u32) {
        self.provoked.insert(spawner);
        self.stance.insert((Party::Npc(spawner), Party::Corvo), true);
    }
}

/// Characters spawned after the scripts spoke of their spawner take what they set.
fn apply_overrides(o: Res<SpawnerOverrides>, mut npcs: Query<(&mut Npc, &FromSpawner), Added<Npc>>) {
    for (mut n, f) in &mut npcs {
        n.enemy = o.against_corvo(f.0, &n.faction, n.enemy_default);
        if let Some(&(b, d, nu)) = o.senses.get(&f.0) {
            n.blind = b;
            n.deaf = d;
            n.numb = nu;
        }
        if let Some(&m) = o.min_health.get(&f.0) {
            n.min_health = m;
        }
    }
}

/// Shots the scripts ordered: (shooter's spawner, target: Corvo or a spawner's character,
/// shots left, until the next, accuracy).
#[derive(Resource, Default)]
pub struct ScriptedShots(Vec<ScriptedShot>);

/// One told to shoot (`DisSeqAct_AIShoot`): the op, who (a spawner), at whom (none: Corvo), how many
/// more (none: till told to stop), the time to the next, how surely.
struct ScriptedShot {
    op: u32,
    who: u32,
    at: Option<u32>,
    left: Option<u32>,
    wait: f32,
    accuracy: f32,
}

#[allow(clippy::too_many_arguments)]
fn scripted_shots(
    time: Res<Time>,
    mut queue: ResMut<ScriptedShots>,
    mut npcs: Query<(Entity, &mut Npc, &FromSpawner, &Transform)>,
    player: Query<&Transform, (With<crate::player::Player>, Without<Npc>)>,
    (mut player_hits, mut npc_hits, mut shots, mut noise): (
        MessageWriter<crate::gameplay::PlayerHit>,
        MessageWriter<crate::gameplay::NpcHit>,
        MessageWriter<crate::npc::NpcShot>,
        MessageWriter<crate::gameplay::Noise>,
    ),
    vm: Option<ResMut<Vm>>,
) {
    if queue.0.is_empty() {
        return;
    }
    let Some(mut vm) = vm else { return };
    let dt = time.delta_secs();
    let ppos = player.single().map(|t| t.translation).ok();
    let spots: Vec<(Entity, u32, Vec3, bool)> = npcs.iter().map(|(e, n, f, t)| (e, f.0, t.translation, n.is_down())).collect();
    for q in queue.0.iter_mut() {
        q.wait -= dt;
        if q.wait > 0.0 || q.left == Some(0) {
            continue;
        }
        let Some((se, mut sn, _, st)) = npcs.iter_mut().find(|(_, n, f, _)| f.0 == q.who && !n.is_down()) else {
            q.left = Some(0);
            vm.went(q.op, q.who, 3);
            continue;
        };
        let target = match q.at {
            None => ppos.map(|p| (None, p)),
            Some(s) => spots.iter().find(|x| x.1 == s && !x.3).map(|x| (Some(x.0), x.2)),
        };
        // (whom it shoots at down: it has done)
        let Some((te, at)) = target else {
            q.left = Some(0);
            vm.went(q.op, q.who, 1);
            continue;
        };
        let from = st.translation + Vec3::Y * 0.5;
        let flat = (at - st.translation).with_y(0.0);
        if flat.length() > 0.1 {
            sn.yaw = (-flat.x).atan2(-flat.z);
        }
        let hit = rand::random::<f32>() < q.accuracy;
        shots.write(crate::npc::NpcShot { from, to: at, bow: sn.ranged >= 2, miss: !hit, saw: false });
        noise.write(crate::gameplay::Noise { corvo: false, pos: from, radius: 40.0, kind: crate::gameplay::NoiseKind::Danger });
        if hit {
            // (the pistol's 20; a character's bullet kills another outright:
            // `m_bInstaDeath_NonPlayerToNPC`)
            match te {
                None => {
                    player_hits.write(crate::gameplay::PlayerHit { npc: se, from, damage: 20.0, kick: false, big: false, push: false, unblockable: false, missile: false });
                }
                Some(e) => {
                    npc_hits.write(crate::gameplay::NpcHit { npc: e, damage: 999.0, kind: crate::gameplay::HitKind::Bullet, from });
                }
            }
        }
        q.left = q.left.map(|n| n - 1);
        // (its pistol's own pace between them)
        q.wait = SHOT_EVERY;
        if q.left == Some(0) {
            vm.went(q.op, q.who, 1);
        }
    }
    queue.0.retain(|q| q.left != Some(0));
}

/// How long a character told to shoot takes over each shot (s): aiming (`m_fAimTime` 0.75) and
/// firing; the reload comes on top in the original.
const SHOT_EVERY: f32 = 1.5;

/// Is a DLC (`eDisDLC_05`) installed with the game?
pub fn dlc_installed(kind: &str) -> bool {
    let Some(n) = kind.rsplit('_').next().filter(|n| n.chars().all(|c| c.is_ascii_digit())) else { return false };
    // (`DH_GAME_DIR`, else the installation the cooker finds: `DISHONORED_DIR`, the usual Steam folders)
    let game = match std::env::var("DH_GAME_DIR") {
        Ok(root) => std::path::Path::new(&root).join("DishonoredGame"),
        Err(_) => match dhcook::find_cooked_dir().and_then(|c| c.parent().map(|g| g.to_path_buf())) {
            Some(g) => g,
            None => return false,
        },
    };
    game.join("DLC/PCConsole").join(format!("DLC{n}")).is_dir()
}

#[allow(clippy::too_many_arguments)]
fn apply_ai_fx(
    vm: Option<ResMut<Vm>>,
    level: Option<Res<LevelInfo>>,
    data: Res<crate::gamedata::Data>,
    mut npcs: Query<(&mut Npc, &FromSpawner, &mut Transform), Without<crate::player::Player>>,
    player: Query<&Transform, With<crate::player::Player>>,
    (colliders, stops): (Query<(&LevelInstance, &InstanceCollider)>, Query<&crate::level::Stops>),
    mut commands: Commands,
    (mut devices, mut patrols): (ResMut<crate::security::Devices>, ResMut<crate::patrol::Patrols>),
    (mut stats, mut sfx, attrs): (ResMut<PlayerStats>, MessageWriter<crate::audio::PostEvent>, Res<crate::gamedata::Attrs>),
    (mut noise, mut plog): (MessageWriter<crate::gameplay::Noise>, ResMut<crate::pickuplog::PickupLog>),
    mut instances: Query<(Entity, &LevelInstance, &mut Transform, &mut Visibility), (Without<Npc>, Without<crate::player::Player>)>,
    mut spawned: Local<std::collections::HashSet<(u32, u32)>>,
    (mut cine, mut shots, mut swarms, mut overrides): (ResMut<Cinematic>, ResMut<ScriptedShots>, Query<&mut crate::swarm::Swarm>, ResMut<SpawnerOverrides>),
    (mut emitters, npc_ents, inst_ents, mut sent, teleporting): (
        Query<&mut crate::particles::ParticleEmitter>,
        Query<(Entity, &FromSpawner, &GlobalTransform), With<Npc>>,
        Query<(Entity, &LevelInstance, &GlobalTransform), Without<Npc>>,
        ResMut<crate::distraction::ScriptDistractions>,
        Query<(Entity, &FromSpawner, &crate::teleport::Teleporting)>,
    ),
) {
    let Some(mut vm) = vm else { return };
    if vm.ai_fx.is_empty() {
        return;
    }
    let fxs = std::mem::take(&mut vm.ai_fx);
    let g = vm.g.clone();
    let actor = |v: &Val| if let Val::Actor(a) = v { g.actors.get(*a as usize) } else { None };
    let spawners = |vals: &[Val]| -> Vec<u32> { vals.iter().filter_map(|v| actor(v).and_then(|a| a.spawner)).collect() };
    let log = std::env::var("DH_SCRIPT_WORLD_LOG").is_ok();
    let ppos = player.single().map(|t| t.translation).ok();
    // where a script value is: Corvo, a spawner's character, an actor
    let live: Vec<(u32, Vec3)> = npcs.iter().map(|(_, f, t)| (f.0, t.translation)).collect();
    let place = |v: &Val| -> Option<Vec3> {
        match v {
            Val::Player => ppos,
            Val::Actor(a) => {
                let a = g.actors.get(*a as usize)?;
                a.spawner.and_then(|s| live.iter().find(|l| l.0 == s).map(|l| l.1)).or(Some(Vec3::from(a.position)))
            }
            _ => None,
        }
    };
    for fx in fxs {
        if log {
            info!("level scripts: {fx:?}");
        }
        match fx {
            AiFx::Patrol { targets, start, stop } => {
                let sp = spawners(&targets);
                let start = start.and_then(|a| g.actors.get(a as usize));
                for (mut n, from, t) in &mut npcs {
                    if !sp.contains(&from.0) || n.is_down() {
                        continue;
                    }
                    // (Stop: an idle request, its patrol and route let go)
                    if stop {
                        n.patrol.stop(&mut patrols);
                        if n.mode == Mode::Patrol {
                            n.home = t.translation;
                            n.set_mode(Mode::Idle);
                        }
                        continue;
                    }
                    // a patrol request: from the start point if any (one of a route's, by its
                    // actor's name, else where it stands), then the nearest route it may take
                    let first = match (start, level.as_ref()) {
                        (Some(s), Some(level)) => {
                            let at = Vec3::from(s.position);
                            let on_route = level
                                .scene
                                .routes
                                .iter()
                                .enumerate()
                                // (of those of its name, the nearest: the sublevels repeat each
                                // other's route and point names)
                                .flat_map(|(ri, r)| r.point_names.iter().enumerate().filter(|(_, p)| **p == s.name).map(move |(i, _)| (ri, i)))
                                .min_by(|a, b| {
                                    let d = |x: &(usize, usize)| level.scene.routes[x.0].points.get(x.1).map_or(f32::MAX, |p| Vec3::from(*p).distance(at));
                                    d(a).total_cmp(&d(b))
                                })
                                .or_else(|| {
                                    level.scene.routes.iter().enumerate().filter(|(_, r)| r.name == s.name).min_by(|a, b| Vec3::from(a.1.at).distance(at).total_cmp(&Vec3::from(b.1.at).distance(at))).map(|(ri, r)| (ri, nearest(&r.points, at)))
                                })
                                .or_else(|| level.scene.routes.iter().enumerate().find_map(|(ri, r)| r.points.iter().position(|p| Vec3::from(*p).distance(at) < 0.5).map(|i| (ri, i))));
                            Some(match on_route {
                                Some((ri, i)) => crate::patrol::First::OnRoute(ri, i),
                                None => crate::patrol::First::At(at.to_array()),
                            })
                        }
                        _ => None,
                    };
                    n.patrol.begin(&mut patrols, first);
                    if matches!(n.mode, Mode::Idle | Mode::Return | Mode::Patrol) {
                        n.set_mode(Mode::Patrol);
                    }
                }
            }
            AiFx::Senses { targets, blind, deaf, numb } => {
                let sp = spawners(&targets);
                for s in &sp {
                    overrides.senses.insert(*s, (blind, deaf, numb));
                }
                for (mut n, from, _) in &mut npcs {
                    if sp.contains(&from.0) {
                        n.blind = blind;
                        n.deaf = deaf;
                        n.numb = numb;
                    }
                }
            }
            AiFx::Disposition { targets, recipients, input, hostile, reciprocate } => {
                let parties = |vals: &[Val]| -> Vec<Party> {
                    let mut out = Vec::new();
                    for v in vals {
                        match v {
                            Val::Player => out.push(Party::Corvo),
                            Val::Str(s) if !s.is_empty() => out.push(Party::faction(s)),
                            Val::Actor(_) => out.extend(spawners(std::slice::from_ref(v)).into_iter().map(Party::Npc)),
                            _ => {}
                        }
                    }
                    out
                };
                let (ts, rs) = (parties(&targets), parties(&recipients));
                match input {
                    0 | 1 => {
                        for t in &ts {
                            for r in &rs {
                                let mut pairs = vec![(t.clone(), r.clone())];
                                if reciprocate {
                                    pairs.push((r.clone(), t.clone()));
                                }
                                for k in pairs {
                                    if input == 0 {
                                        overrides.stance.insert(k, hostile);
                                    } else {
                                        overrides.stance.remove(&k);
                                    }
                                }
                            }
                        }
                    }
                    _ => overrides.stance.retain(|(a, b), _| !ts.contains(a) && !(reciprocate && ts.contains(b))),
                }
                // the characters concerned take their stance toward Corvo anew
                let touched = |s: u32, f: &str| ts.iter().chain(&rs).any(|p| *p == Party::Npc(s) || *p == Party::faction(f) || *p == Party::Corvo);
                for (mut n, from, _) in &mut npcs {
                    if touched(from.0, &n.faction) {
                        let before = n.enemy;
                        n.enemy = overrides.against_corvo(from.0, &n.faction, n.enemy_default);
                        if log && before != n.enemy {
                            info!("level scripts: {} ({}) {} Corvo", n.name, n.faction, if n.enemy { "turns on" } else { "stands with" });
                        }
                    }
                }
            }
            AiFx::IgnoreDeath { targets, ignorers } => {
                let by = spawners(&ignorers);
                for s in spawners(&targets) {
                    // (by everyone stays so; else these too)
                    match overrides.ignored_deaths.get_mut(&s) {
                        Some(who) if who.is_empty() => {}
                        Some(who) if !by.is_empty() => {
                            for b in &by {
                                if !who.contains(b) {
                                    who.push(*b);
                                }
                            }
                        }
                        _ => {
                            overrides.ignored_deaths.insert(s, by.clone());
                        }
                    }
                }
            }
            AiFx::MinHealth { targets, min } => {
                let sp = spawners(&targets);
                for s in &sp {
                    overrides.min_health.insert(*s, min);
                }
                for (mut n, from, _) in &mut npcs {
                    if sp.contains(&from.0) {
                        n.min_health = min;
                    }
                }
            }
            AiFx::Collision { targets, kind } => {
                let insts: Vec<u32> = targets.iter().filter_map(|v| actor(v)).flat_map(|a| a.instances.clone()).collect();
                for (li, c) in &colliders {
                    if !insts.contains(&li.index) {
                        continue;
                    }
                    for e in [Some(c.0), c.1].into_iter().flatten() {
                        if let Ok(s) = stops.get(e) {
                            commands.entity(e).try_insert(s.groups(Some(&kind)));
                        } else if crate::kismet::collision_blocks(&kind) {
                            // (a loose prop's body)
                            commands.entity(e).try_remove::<ColliderDisabled>();
                        } else {
                            commands.entity(e).try_insert(ColliderDisabled);
                        }
                    }
                }
            }
            AiFx::Wall { targets, cmd } => {
                for a in targets.iter().filter_map(|v| actor(v)) {
                    if let Some(i) = devices.find(&a.name, Vec3::from(a.position)) {
                        devices.control_wall(i, cmd);
                    }
                }
            }
            AiFx::Bell { targets, on } => {
                for a in targets.iter().filter_map(|v| actor(v)) {
                    if let Some(i) = devices.find(&a.name, Vec3::from(a.position)) {
                        if let Some((s, at)) = devices.ring(i, on) {
                            sfx.write(crate::audio::PostEvent::named(&s, Some(at)));
                        }
                    }
                }
            }
            AiFx::Plug { receptacles, plug } => {
                for a in receptacles.iter().filter_map(|v| actor(v)) {
                    if let Some(i) = devices.find(&a.name, Vec3::from(a.position)) {
                        devices.plug(i, plug);
                    }
                }
            }
            AiFx::GivePickup(op) => give_pickup(&g.ops[op as usize].props, &data, &attrs, &mut stats, &mut plog, &mut vm),
            AiFx::Noise { maker, at, loudness, radius, kind } => {
                let radius = radius.or(data.0.noise_loudness.get(&loudness).copied()).unwrap_or(5.0);
                if let Some(pos) = at.iter().chain(maker.iter()).find_map(|v| place(v)) {
                    noise.write(crate::gameplay::Noise { corvo: false, pos, radius, kind });
                }
            }
            AiFx::Distract { targets, to } => {
                let sp = spawners(&targets);
                // (a distractor: it goes and plays its scene, as a passer-by would; 0x00b63ed0)
                let distractor = level.as_ref().and_then(|l| {
                    let a = to.iter().find_map(|v| actor(v))?;
                    l.scene
                        .distractors
                        .iter()
                        .enumerate()
                        .filter(|(_, d)| d.name == a.name)
                        .min_by(|x, y| Vec3::from(x.1.position).distance(Vec3::from(a.position)).total_cmp(&Vec3::from(y.1.position).distance(Vec3::from(a.position))))
                        .map(|(i, _)| i)
                });
                if let Some(di) = distractor {
                    sent.0.extend(sp.iter().map(|s| (*s, di)));
                    continue;
                }
                let Some(at) = to.iter().find_map(|v| place(v)) else { continue };
                for (mut n, from, _) in &mut npcs {
                    if sp.contains(&from.0) && !n.is_down() && n.mode != Mode::Combat {
                        n.target = Some(at);
                        n.last_seen = Some(at);
                        n.set_mode(Mode::Investigate);
                    }
                }
            }
            AiFx::Suspicion { targets, suspecting } => {
                // (the brain's suspicion level, either way: the only way back to unsuspecting,
                // 0x00B4E770)
                let sp = spawners(&targets);
                for (mut n, from, _) in &mut npcs {
                    if sp.contains(&from.0) && !n.is_down() {
                        n.suspecting = suspecting;
                    }
                }
            }
            AiFx::Search { targets, around, abort } => {
                let sp = spawners(&targets);
                let at = around.iter().find_map(|v| place(v));
                for (mut n, from, t) in &mut npcs {
                    if !sp.contains(&from.0) || n.is_down() {
                        continue;
                    }
                    if abort {
                        if n.mode == Mode::Search {
                            n.set_mode(Mode::Return);
                        }
                        n.scripted_search = false;
                    } else {
                        n.last_seen = Some(at.or(n.last_seen).unwrap_or(t.translation));
                        n.alert = crate::npc::Alert::Suspicious;
                        // (a scripted search makes it suspect, 0x00B63770)
                        n.suspecting = true;
                        n.set_mode(Mode::Search);
                        n.scripted_search = true;
                    }
                }
            }
            AiFx::AshOnDeath { targets } => {
                let sp = spawners(&targets);
                for (mut n, from, _) in &mut npcs {
                    if sp.contains(&from.0) {
                        n.ash_on_death = true;
                    }
                }
            }
            AiFx::BrainFlags { targets, flags, input } => {
                let sp = spawners(&targets);
                let bits = flags.iter().filter(|&&f| f < 8).fold(0u8, |a, &f| a | 1 << f);
                for (mut n, from, _) in &mut npcs {
                    if !sp.contains(&from.0) {
                        continue;
                    }
                    n.brain_flags = match input {
                        0 => n.brain_flags | bits,
                        1 => n.brain_flags & !bits,
                        _ => n.brain_flags ^ bits,
                    };
                    if log {
                        info!("level scripts: spawner {} brain flags {:#04b}", from.0, n.brain_flags);
                    }
                }
            }
            AiFx::Simple { targets, to, panic, start } => {
                let sp = spawners(&targets);
                let before = to.iter().find_map(|v| place(v));
                for (e, from, _) in &npc_ents {
                    if !sp.contains(&from.0) {
                        continue;
                    }
                    if log {
                        info!("level scripts: spawner {} {} ({})", from.0, if panic { "panics" } else { "begs" }, if start { "start" } else { "abort" });
                    }
                    if panic {
                        if let Ok((mut n, _, _)) = npcs.get_mut(e) {
                            if start && !n.is_down() {
                                n.set_mode(Mode::Flee);
                            }
                        }
                    } else if start {
                        if let (Some(p), Ok((mut n, _, t))) = (before, npcs.get_mut(e)) {
                            let d = p - t.translation;
                            if d.xz().length() > 0.1 {
                                n.yaw = (-d.x).atan2(-d.z);
                            }
                        }
                        commands.entity(e).try_insert(Begging::default());
                    } else {
                        commands.entity(e).queue(|mut ec: EntityWorldMut| {
                            if let Some(mut b) = ec.get_mut::<Begging>() {
                                b.stop = true;
                            }
                        });
                    }
                }
            }
            AiFx::Guard { targets, home, stop, radius } => {
                let sp = spawners(&targets);
                let at = home.iter().find_map(|v| place(v));
                for (mut n, from, _) in &mut npcs {
                    if !sp.contains(&from.0) || n.is_down() {
                        continue;
                    }
                    n.guard = (if stop { 0.0 } else { radius }, 0.0);
                    if std::env::var_os("DH_NPC_LOG").is_some() {
                        info!("guard order{}: {} ({}, spawner {}) at {:?}, heeds within {radius:.0} m, {:?}", if stop { " ended" } else { "" }, n.name, n.pawn, from.0, at, n.mode);
                    }
                    if stop {
                        // (a guard order ended: idle, its patrol gone with it)
                    } else if let Some(h) = at {
                        // (a guard order takes the patrol's place: its route let go)
                        n.patrol.stop(&mut patrols);
                        n.home = h;
                        if matches!(n.mode, Mode::Patrol | Mode::Idle | Mode::Return) {
                            n.set_mode(Mode::Idle);
                        }
                    }
                }
            }
            // the Teleport Spell (`teleport.rs`), its destination's way turned; the dead are taken
            // away by it (the assassins Corvo kills over the Empress), before left lying
            AiFx::Teleport { op, targets, to, spot, delay, set_home, unbent } => {
                use crate::teleport::{Teleporting, To};
                let sp = spawners(&targets);
                let foot = Vec3::Y * crate::npc::NPC_CENTER;
                let at = to.iter().find_map(|v| match actor(v) {
                    Some(a) if spot || a.spawner.is_none() => Some(Vec3::from(a.position) + foot),
                    _ => place(v),
                });
                let yaw = to.iter().find_map(|v| actor(v)).map(|a| a.yaw);
                for s in sp {
                    let e = npc_ents.iter().find(|x| x.1 .0 == s).map(|x| x.0);
                    let down = npcs.iter().find(|x| x.1 .0 == s).is_some_and(|(n, _, _)| n.is_down());
                    match (e, at) {
                        (Some(e), Some(at)) => {
                            let to = if down { To::Nowhere } else { To::Spot(at, yaw) };
                            commands.entity(e).try_insert(Teleporting::new(to, delay, set_home, Some(op)).unbent(unbent));
                        }
                        (Some(_), None) => vm.went(op, s, 2),
                        _ => vm.never_went(op, s),
                    }
                }
            }
            AiFx::StopTeleport { op } => {
                for (e, f, tp) in &teleporting {
                    if tp.op() == Some(op) && tp.here() {
                        commands.entity(e).try_remove::<crate::teleport::Teleporting>();
                        if let Some((mut n, _, _)) = npcs.iter_mut().find(|x| x.1 .0 == f.0) {
                            n.blinking = false;
                        }
                        vm.went(op, f.0, 2);
                    }
                }
            }
            AiFx::ClearAttention { targets, from: whom, secs } => {
                // (for its time it pays Corvo none: `m_fForHowLong`, 9,999 s for the prologue's
                // assassins; another it was fighting it lets be)
                let (sp, others) = (spawners(&targets), spawners(&whom));
                let corvo = whom.is_empty() || whom.contains(&Val::Player);
                for (mut n, from, _) in &mut npcs {
                    if !sp.contains(&from.0) || n.is_down() {
                        continue;
                    }
                    if whom.is_empty() || !others.is_empty() {
                        n.foe = None;
                        n.psychic_foes.retain(|s| !whom.is_empty() && !others.contains(s));
                    }
                    if corvo {
                        n.awareness = 0.0;
                        n.sees_player = false;
                        n.heedless = n.heedless.max(secs);
                        if n.mode != Mode::Combat {
                            n.alert = crate::npc::Alert::Unaware;
                        }
                    }
                }
            }
            AiFx::Psychic { targets, at, on } => {
                // (of another: its foe wherever he is, Slackjaw's of Granny Rags; before, of Corvo
                // whoever it was)
                let (sp, foes) = (spawners(&targets), spawners(&at));
                let corvo = at.is_empty() || at.contains(&Val::Player);
                for (mut n, from, _) in &mut npcs {
                    if !sp.contains(&from.0) {
                        continue;
                    }
                    if corvo {
                        n.psychic = on;
                    }
                    n.psychic_foes.retain(|s| !foes.contains(s));
                    if on {
                        n.psychic_foes.extend(&foes);
                    }
                }
            }
            AiFx::Follow { op, targets, leader, stop } => {
                let sp = spawners(&targets);
                let who = leader.iter().find_map(|v| match v {
                    Val::Player => Some(u32::MAX),
                    Val::Actor(a) => g.actors.get(*a as usize).and_then(|a| a.spawner),
                    _ => None,
                });
                let mut aborted = false;
                for (mut n, from, _) in &mut npcs {
                    if sp.contains(&from.0) {
                        let was = std::mem::replace(&mut n.follow, if stop { None } else { who.map(|w| (w, op)) });
                        aborted |= stop && was.is_some();
                    }
                }
                if aborted {
                    vm.signal(op, 1);
                }
            }
            AiFx::SpawnStealable { pickup, targets } => {
                let Some(level) = level.as_ref() else { continue };
                let Some(p) = level.scene.pickups.get(pickup as usize) else { continue };
                let sp = spawners(&targets);
                let Some((npc, at)) = npc_ents.iter().find(|(_, f, _)| sp.contains(&f.0)).map(|(e, _, g)| (e, g.translation())) else { continue };
                if !spawned.insert((pickup, u32::MAX)) {
                    continue;
                }
                let mut meshes = Vec::new();
                for (e, li, mut t, mut v) in &mut instances {
                    if Some(li.index) == p.instance {
                        t.translation = at;
                        *v = Visibility::Inherited;
                        meshes.push((e, *t));
                    }
                }
                let pk = crate::interact::make_pickup(level, &data, pickup as usize, meshes.iter().map(|m| m.0).collect());
                if log {
                    info!("level scripts: {} put in a pocket", pk.label);
                }
                commands.spawn((pk, Transform::from_translation(at), crate::pickpocket::Pocket::new(npc, meshes, at, 1), DespawnOnExit(GameState::InGame)));
            }
            AiFx::SpawnPickup { pickup, at, actor } => {
                let Some(level) = level.as_ref() else { continue };
                let Some(p) = level.scene.pickups.get(pickup as usize) else { continue };
                // (one for each point it was made at: the first the level's own mesh, moved there,
                // the others copies of it)
                let copy = spawned.iter().any(|k| k.0 == pickup);
                if !spawned.insert((pickup, actor.unwrap_or(u32::MAX))) {
                    continue;
                }
                // its mesh, moved to the spawn point and shown
                let mut entities = Vec::new();
                for (e, li, mut t, mut v) in &mut instances {
                    if Some(li.index) == p.instance {
                        if copy {
                            let c = commands.entity(e).clone_and_spawn().insert((Transform { translation: at, ..*t }, Visibility::Inherited)).id();
                            entities.push(c);
                        } else {
                            t.translation = at;
                            *v = Visibility::Inherited;
                            entities.push(e);
                        }
                    }
                }
                let pk = crate::interact::make_pickup(level, &data, pickup as usize, entities);
                if log {
                    info!("level scripts: a factory makes {} at {at:.2} ({} meshes)", pk.label, pk.entities.len());
                }
                let mut made = commands.spawn((pk, Transform::from_translation(at), DespawnOnExit(GameState::InGame)));
                if let Some(a) = actor {
                    made.insert(crate::interact::ScriptActor(a));
                }
            }
            AiFx::RatsGo { swarms: who, to } => {
                let Some(at) = to.iter().find_map(|v| place(v)) else { continue };
                let ids: Vec<u32> = who.iter().filter_map(|v| actor(v).and_then(|a| a.rat_spawner)).collect();
                for mut s in &mut swarms {
                    if s.spawner.is_some_and(|i| ids.contains(&i)) {
                        if let Some(w) = s.wild.as_mut() {
                            w.home = at;
                            w.goal = at;
                            w.wait = 0.0;
                        }
                    }
                }
            }
            AiFx::HoldFire { op } => shots.0.retain(|s| s.op != op),
            AiFx::Shoot { op, shooters, target, shots: n, accuracy } => {
                let at = target.iter().find_map(|v| match v {
                    Val::Player => Some(None),
                    Val::Actor(a) => g.actors.get(*a as usize).and_then(|a| a.spawner).map(Some),
                    _ => None,
                });
                let Some(at) = at else { continue };
                for s in spawners(&shooters) {
                    // (one shooting for another op gives that up)
                    for old in shots.0.extract_if(.., |x| x.who == s) {
                        if old.op != op {
                            vm.went(old.op, s, 3);
                        }
                    }
                    shots.0.push(ScriptedShot { op, who: s, at, left: n, wait: 0.75, accuracy });
                }
            }
            AiFx::Attach { targets, attachments, detach } => {
                // the carrier: a character, else a placed mesh (a physics prop, a mover)
                let carrier = targets.iter().find_map(|v| {
                    let Val::Actor(a) = v else { return None };
                    let a = g.actors.get(*a as usize)?;
                    if let Some(s) = a.spawner {
                        return npc_ents.iter().find(|(_, f, _)| f.0 == s).map(|(e, _, gt)| (e, gt.translation()));
                    }
                    inst_ents.iter().find(|(_, li, _)| a.instances.contains(&li.index)).map(|(e, _, gt)| (e, gt.translation()))
                });
                let parts: Vec<u32> = attachments.iter().filter_map(|v| if let Val::Actor(b) = v { g.actors.get(*b as usize) } else { None }).flat_map(|b| b.particles.clone()).collect();
                if parts.is_empty() {
                    continue;
                }
                for mut em in &mut emitters {
                    if !parts.contains(&em.index) {
                        continue;
                    }
                    match (detach, carrier) {
                        (false, Some((e, at))) => {
                            let here = em.xf().w_axis.truncate();
                            em.attach(Some((e, here - at)));
                        }
                        _ => em.attach(None),
                    }
                }
            }
            AiFx::Cinematic { on, held, hide_player, stripes } => {
                let on = on.unwrap_or(!cine.on);
                *cine = Cinematic { on, held, stripes, hide_player, since: 0.0, input_off: cine.input_off, director: cine.director, talk: cine.talk, talk_since: cine.talk_since };
            }
            AiFx::Arm { targets, item, add } => {
                // the kind of weapon by its tweak or class (`Twk_Inv_SwordThug`, `DishonoredWepSword`,
                // `DisWepNPCAssassinHand`, pistols, crossbows)
                let it = item.to_ascii_lowercase();
                // Corvo's own: his sword (or everything) taken or given back, a pistol given
                if targets.iter().any(|v| matches!(v, Val::Player)) {
                    if it.contains("sword") || (!add && it.ends_with("dishonoredinventoryitem")) {
                        stats.unarmed = !add;
                    } else if it.contains("pistol") {
                        // (the first given, the Tower's: the pistol alone, neither crossbow nor Heart)
                        stats.set_weapon(crate::powers::Power::Pistol, add);
                    } else if it.contains("crossbow") {
                        stats.set_weapon(crate::powers::Power::Crossbow, add);
                    } else if it.contains("heart") {
                        stats.set_weapon(crate::powers::Power::Heart, add);
                    }
                }
                let sp = spawners(&targets);
                for (mut n, from, _) in &mut npcs {
                    if !sp.contains(&from.0) {
                        continue;
                    }
                    if !add && it.ends_with("dishonoredinventoryitem") {
                        // (all it carries, by their base class: two of the slaughterhouse's workers)
                        (n.has_sword, n.ranged) = (false, 0);
                    } else if it.contains("sword") {
                        n.has_sword = add;
                    } else if it.contains("assassinhand") {
                        n.ranged = if add { 3 } else if n.ranged == 3 { 0 } else { n.ranged };
                    } else if it.contains("pistol") {
                        n.ranged = if add { 1 } else if n.ranged == 1 { 0 } else { n.ranged };
                    } else if it.contains("crossbow") || it.contains("bow") {
                        n.ranged = if add { 2 } else if n.ranged == 2 { 0 } else { n.ranged };
                    }
                }
            }
            AiFx::Track { npcs: who, target, on, turn, how } => {
                let at = target.iter().find_map(|v| match v {
                    Val::Player => Some(None),
                    Val::Actor(a) => g.actors.get(*a as usize).and_then(|a| a.spawner).map(Some),
                    _ => None,
                });
                let sp = spawners(&who);
                for (e, f, _) in npc_ents.iter() {
                    if !sp.contains(&f.0) {
                        continue;
                    }
                    match (on, at) {
                        (true, Some(at)) => {
                            commands.entity(e).try_insert(Tracking(at, turn, how));
                        }
                        _ => {
                            commands.entity(e).try_remove::<(Tracking, crate::npc::SceneLook)>();
                        }
                    }
                }
            }
            AiFx::GoTo { op, who, to, run, firm, align, home, track, spot, tries } => {
                let Some(at) = actor(&to).filter(|_| spot).map(|a| Vec3::from(a.position)).or_else(|| place(&to)) else {
                    for s in who {
                        vm.went(op, s, 2);
                    }
                    continue;
                };
                let mover = match &to {
                    Val::Player => Some(u32::MAX),
                    v => actor(v).and_then(|a| a.spawner),
                }
                .filter(|_| track && !spot);
                let (yaw, nav_point) = match actor(&to).filter(|a| spot || a.spawner.is_none()) {
                    Some(a) => (align.then_some(a.yaw), (home && a.class == "DishonoredNavPoint").then_some(if let Val::Actor(a) = &to { *a } else { 0 })),
                    None => (None, None),
                };
                let mut missing = Vec::new();
                for s in who {
                    let mut there = false;
                    for (mut n, from, _) in &mut npcs {
                        if from.0 != s {
                            continue;
                        }
                        there = true;
                        if n.is_down() {
                            vm.went(op, s, 3);
                            continue;
                        }
                        // (one order at a time: the last one given)
                        if let Some(old) = n.go.replace(crate::npc::GoTo { op, to: at, mover, yaw, run, firm, home, nav_point, t: 0.0, slow: 0.0, turning: 0.0 }).filter(|old| old.op != op) {
                            vm.went(old.op, s, 3);
                        }
                        n.halted = false;
                    }
                    if !there {
                        missing.push(s);
                    }
                }
                // (just being spawned: a moment)
                if tries < 90 && !missing.is_empty() {
                    vm.ai_fx.push(AiFx::GoTo { op, who: missing, to, run, firm, align, home, track, spot, tries: tries + 1 });
                } else {
                    for s in missing {
                        vm.never_went(op, s);
                    }
                }
            }
            AiFx::StopGoing { op } => {
                for (mut n, _, t) in &mut npcs {
                    if n.go.as_ref().is_some_and(|g| g.op == op) {
                        n.go = None;
                        n.target = None;
                        if !n.patrol.on {
                            n.home = t.translation;
                        }
                    }
                }
            }
            AiFx::RingAlarm { targets, at } => {
                // (`ForceRingAlarm`, 0x00b3faf0, as roshan's r614/blink research decoded it: it
                // suspects, its attention at investigating where the enemy is, and it runs to the
                // nearest bell, `security::alarms`; before, it fought Corvo from where it stood,
                // knowing where he was)
                let sp = spawners(&targets);
                let at = at.iter().find_map(|v| place(v)).or(ppos);
                for (mut n, from, t) in &mut npcs {
                    if sp.contains(&from.0) && !n.is_down() {
                        n.suspecting = true;
                        n.sent_to_ring = true;
                        n.last_seen = Some(at.unwrap_or(t.translation));
                        if n.mode != Mode::Combat {
                            n.alert = crate::npc::Alert::Suspicious;
                            n.set_mode(Mode::Search);
                        }
                    }
                }
            }
        }
    }
}

/// The scripts' hand on time and Corvo's powers: bent time (a minute at most, should a
/// script never end it), active powers cancelled, and his abstract items counted for them.
fn script_time(
    vm: Option<ResMut<Vm>>,
    time: Res<Time<Real>>,
    mut tc: ResMut<crate::gameplay::TimeControl>,
    mut powers: ResMut<crate::powers::Powers>,
    mut stats: ResMut<PlayerStats>,
    data: Res<crate::gamedata::Data>,
    settings: Res<crate::settings::Settings>,
    mut possession: ResMut<crate::possession::Possession>,
) {
    if let Some((_, t)) = tc.scripted.as_mut() {
        *t += time.delta_secs();
        if *t > 60.0 {
            tc.scripted = None;
        }
    }
    tc.step_script(time.delta_secs());
    let Some(mut vm) = vm else { return };
    for (to, secs) in std::mem::take(&mut vm.bend_time) {
        tc.scripted = to.map(|(world, _, _)| (world.max(0.0), 0.0));
        tc.script_secs = secs.max(0.0);
        if let Some((_, own, look)) = to {
            (tc.script_own, tc.script_look) = (own.clamp(0.0, 1.0), look);
        }
    }
    // health and mana set, elixirs and upgrades given, keys taken
    for (h, m) in std::mem::take(&mut vm.vitals) {
        if let Some(h) = h {
            stats.health = (stats.max_health * h / 100.0).clamp(1.0, stats.max_health);
        }
        if let Some(m) = m {
            stats.mana = (stats.max_mana * m / 100.0).clamp(0.0, stats.max_mana);
        }
    }
    for (mana, n, set) in std::mem::take(&mut vm.elixirs) {
        if set {
            *(if mana { &mut stats.mana_elixirs } else { &mut stats.health_elixirs }) = 0;
        }
        if n >= 0 {
            let capacity = data.pawn(if mana { "m_nMaxManaElixir" } else { "m_nMaxHealthElixir" }, 10.0).max(0.0) as u32;
            stats.give_elixirs(mana, n as u32, capacity);
        } else {
            let e = if mana { &mut stats.mana_elixirs } else { &mut stats.health_elixirs };
            *e = e.saturating_sub(n.unsigned_abs());
        }
    }
    for u in std::mem::take(&mut vm.upgrades) {
        stats.add_upgrade(&u);
    }
    for k in std::mem::take(&mut vm.keys_taken) {
        stats.keys.retain(|x| !x.eq_ignore_ascii_case(&k));
    }
    for op in std::mem::take(&mut vm.inventory_ops) {
        stats.stash(&op, &data, settings.difficulty);
    }
    if vm.has_stash != stats.stash.is_some() {
        vm.has_stash = stats.stash.is_some();
    }
    let capacities = data.ammo_capacities(&stats, settings.difficulty);
    for (how, list) in std::mem::take(&mut vm.ammo_mods) {
        for (ty, n) in list {
            let Some(&capacity) = capacities.get(ty as usize) else { continue };
            // (a gadget not had stays not had)
            let Some(v) = crate::gadgets::ammo_mut(&mut stats, ty, how != 1 || n > 0) else { continue };
            *v = match how {
                1 => (n.max(0) as u32).min(capacity),
                2 => v.saturating_sub(n.max(0) as u32),
                _ => v.saturating_add((n.max(0) as u32).min(capacity.saturating_sub(*v))),
            };
        }
    }
    // items put in Corvo's hands: empty hands (the sword away), the sword, or a left-hand one
    let equips = std::mem::take(&mut vm.equip);
    for (targets, item, left_hand, at_once) in equips {
        if !targets.iter().any(|v| matches!(v, Val::Player)) {
            continue;
        }
        let it = item.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        // (a power's bare hand, in place of what it holds)
        let bare = || crate::powers::SHORTCUT_ORDER.iter().copied().find(|p| !p.is_gadget() && p.owned(&stats)).filter(|_| powers.selected.is_gadget() || powers.selected == crate::powers::Power::Empty);
        let left = match it.as_str() {
            // (his left hand's alone, `EDisEquipUsage_Secondary`, leaves the sword be: Daud bleeding
            // his hand on Timsh's altar has it to cut with; before, it was gone)
            "dishonoreditemempty" if left_hand => {
                if powers.selected != crate::powers::Power::Empty {
                    powers.put_away = Some(powers.selected);
                    powers.selected = crate::powers::Power::Empty;
                }
                None
            }
            "dishonoreditemempty" => {
                stats.sheathed = true;
                stats.sheath_at_once = at_once;
                None
            }
            "dishonoredwepsword" => {
                // (put in his hand, he has it: a challenge's loadout after its inventory was
                // emptied)
                stats.sheathed = false;
                stats.sheath_at_once = at_once;
                stats.unarmed = false;
                None
            }
            "dishonoredweppistol" => Some(crate::powers::Power::Pistol),
            "diswepcrossbow" | "disdlc06wepcrossbow" => Some(crate::powers::Power::Crossbow),
            "diswepgrenade" => Some(crate::powers::Power::Grenade),
            "disgadget_heart" => Some(crate::powers::Power::Heart),
            "disitempowers" => match powers.put_away.filter(|p| !p.is_gadget() && p.owned(&stats)) {
                Some(p) if powers.selected == crate::powers::Power::Empty => Some(p),
                _ => bare(),
            },
            _ => None,
        };
        if let Some(l) = left {
            powers.put_away = None;
            powers.selected = l;
        }
    }
    // (the power named, `m_pPowerClass`, or all; before, any stopped Bend Time and Dark Vision and
    // none let go of whom he possessed)
    for class in std::mem::take(&mut vm.cancel_powers) {
        let is = |p: &str| class.is_empty() || class.ends_with(p);
        if is("_BendTime") {
            tc.bend_remaining = 0.0;
        }
        if is("_DarkVision") {
            powers.dark_vision = false;
        }
        if is("_Possess") && possession.host.is_some() {
            possession.exit_requested = true;
        }
    }
    // Daud carried from one story to the next: kept at The Knife of Dunwall's end, taken up
    // at The Brigmore Witches' start (his powers, upgrades, charms, money and gear; whole in
    // body and with this map's counts begun afresh)
    if let Some(high_chaos) = vm.transition_out.take() {
        crate::save::write_transition(&crate::save::Transition { high_chaos, stats: stats.clone() });
        info!("level scripts: Daud kept for The Brigmore Witches ({} chaos)", if high_chaos { "high" } else { "low" });
    }
    if let Some(t) = vm.transition_in.take() {
        let mut s = *t;
        s.health = s.max_health;
        s.mana = s.max_mana;
        s.mana_cap = s.max_mana;
        s.dead = false;
        s.game_over = None;
        s.kills = 0;
        s.knockouts = 0;
        s.times_detected = 0;
        s.civilians_killed = 0;
        *stats = s;
        info!("level scripts: Daud taken up from The Knife of Dunwall");
    }
    // the statistics the scripts read (`DisSeqAct_GetPlayerStat`), and those they reset
    for name in std::mem::take(&mut vm.stat_resets) {
        stats.counters.insert(name, 0);
    }
    if stats.is_changed() || vm.stat_values.is_empty() {
        for name in crate::kismet::PLAYER_STATS {
            let v = stats.stat(name);
            vm.stat_values.insert(name.to_string(), v);
        }
    }
    if stats.is_changed() || vm.item_counts.is_empty() {
        let mut counts: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
        for (k, v) in &stats.items {
            *counts.entry(k.clone()).or_default() += v;
        }
        // (notes the scripts gave, uncounted: one each)
        for n in &stats.notes {
            counts.entry(n.clone()).or_insert(1);
        }
        vm.item_counts = counts;
        // (his upgrades, for `DisDLC07SeqAct_CheckPlayerUpgrade`)
        vm.player_upgrades = stats.upgrades.clone();
    }
}

/// The scripts' switches where the world reads them: Blood Thirst's adrenaline held empty while
/// it's off, the game's own tutorials held back.
fn sync_switches(vm: Option<Res<Vm>>, mut sw: ResMut<crate::kismet::ScriptSwitches>, mut stats: ResMut<PlayerStats>, mut tw: ResMut<crate::tutwindow::TutorialWindow>, mut cine: ResMut<Cinematic>) {
    let Some(vm) = vm else { return };
    // (the player's controls the scripts switched off: `SeqAct_ToggleInput`)
    if cine.input_off != vm.input_off {
        cine.input_off = vm.input_off;
    }
    let talk = vm.holds_player();
    if cine.talk != talk {
        cine.talk = talk;
        if talk.is_none() {
            cine.talk_since = 0.0;
        }
    }
    if sw.0 != vm.switches {
        sw.0 = vm.switches.clone();
    }
    if sw.0.adrenaline_off && stats.adrenaline > 0.0 {
        stats.adrenaline = 0.0;
    }
    if tw.held != sw.0.systemic_off {
        tw.held = sw.0.systemic_off;
    }
}

/// Characters the scripts put in the foreground group (`DisSeqAct_OutsiderConfig`): their
/// parts' materials drawn with their depths squeezed to the front, at the world's view.
fn foreground_npcs(
    vm: Option<Res<Vm>>,
    parts: Query<(&MeshMaterial3d<crate::ue3mat::Ue3Material>, &ChildOf), With<crate::npc::NpcPart>>,
    parents: Query<&ChildOf>,
    npcs: Query<&FromSpawner, With<Npc>>,
    mut mats: ResMut<Assets<crate::ue3mat::Ue3Material>>,
    mut done: Local<std::collections::HashSet<AssetId<crate::ue3mat::Ue3Material>>>,
) {
    let Some(vm) = vm else { return };
    if vm.foreground.is_empty() {
        return;
    }
    for (m, child) in &parts {
        let Ok(root) = parents.get(child.parent()) else { continue };
        let Ok(from) = npcs.get(root.parent()) else { continue };
        if !vm.foreground.contains(&from.0) || done.contains(&m.0.id()) {
            continue;
        }
        if let Some(mut mat) = mats.get_mut(&m.0) {
            mat.key.foreground_world = true;
        }
        done.insert(m.0.id());
    }
}

/// The scripts' traces (`SeqAct_Trace`): the world's walls and props between the two places
/// (not its characters, as `bTraceWorld` alone), the distance to what stops it.
fn script_traces(vm: Option<ResMut<Vm>>, rapier: bevy_rapier3d::prelude::ReadRapierContext) {
    use bevy_rapier3d::prelude::{CollisionGroups, Group, QueryFilter};
    let Some(mut vm) = vm else { return };
    if vm.traces.is_empty() {
        return;
    }
    let ctx = rapier.single().ok();
    for (op, a, b) in std::mem::take(&mut vm.traces) {
        let d = a.distance(b);
        let hit = (d > 0.001)
            .then_some(())
            .and(ctx.as_ref())
            .and_then(|c| c.cast_ray(a, (b - a) / d, d, true, QueryFilter::default().exclude_sensors().groups(CollisionGroups::new(Group::ALL, crate::level::GROUP_SHOT | crate::level::GROUP_PROP))))
            .map(|(_, toi)| toi);
        vm.trace_done(op, hit.is_some(), hit.unwrap_or(d));
    }
}

/// Heads the scripts change (`DisDLC06SeqAct_NPCSetHeadMesh`: Billie Lurk's in Daud's base):
/// the character's head parts for those of its type's other head (`NpcType::variants`, by the
/// index), on the same body and skeleton.
fn scripted_heads(
    mut commands: Commands,
    vm: Option<ResMut<Vm>>,
    assets: Option<Res<crate::level::GameAssets>>,
    level: Option<Res<crate::level::LevelInfo>>,
    npcs: Query<&FromSpawner, With<Npc>>,
    parents: Query<&ChildOf>,
    mut parts: Query<(Entity, &crate::npc::NpcPart, &ChildOf, &mut Mesh3d)>,
) {
    let (Some(mut vm), Some(assets), Some(level)) = (vm, assets, level) else { return };
    if vm.head_meshes.is_empty() {
        return;
    }
    for (s, index) in std::mem::take(&mut vm.head_meshes) {
        for (e, part, child, mut mesh) in &mut parts {
            if part.lod != 0 {
                continue;
            }
            let Ok(root) = parents.get(child.parent()) else { continue };
            if npcs.get(root.parent()).map(|f| f.0) != Ok(s) {
                continue;
            }
            let Some(vis) = assets.npc_types.get(part.npc_type as usize).and_then(|v| v.as_ref()) else { continue };
            // (only the head's parts: their place among the head's)
            if !vis.parts.mats.get(part.index as usize).is_some_and(|m| m.0) {
                continue;
            }
            let k = vis.parts.mats.iter().take(part.index as usize).filter(|m| m.0).count();
            // the head's type: its base's variant at that index
            let base = level.scene.npc_types.iter().position(|t| t.variants.iter().any(|v| v.0 == part.npc_type)).unwrap_or(part.npc_type as usize);
            let Some(&(to, _)) = level.scene.npc_types.get(base).and_then(|t| t.variants.get(index)) else { continue };
            let Some(other) = assets.npc_types.get(to as usize).and_then(|v| v.as_ref()) else { continue };
            let heads: Vec<usize> = other.parts.mats.iter().enumerate().filter(|(_, m)| m.0).map(|(i, _)| i).collect();
            let Some(&j) = heads.get(k) else { continue };
            let Some((m, mat)) = other.parts.parts.get(j) else { continue };
            mesh.0 = m.clone();
            let mut ec = commands.entity(e);
            ec.remove::<(MeshMaterial3d<crate::lightmap::WorldMaterial>, MeshMaterial3d<crate::ue3mat::Ue3Material>)>();
            mat.apply(&mut ec);
        }
    }
}

/// Triggers attached to something a scene moves (`SeqAct_AttachToActor`: a trap in Draper's
/// sewers) go with it, from where it was as they were attached.
fn ride_triggers(vm: Option<ResMut<Vm>>, insts: Query<(&crate::level::LevelInstance, &GlobalTransform)>) {
    let Some(mut vm) = vm else { return };
    if vm.touch_ride.is_empty() {
        return;
    }
    let g = vm.g.clone();
    let rides: Vec<(u32, u32)> = vm.touch_ride.iter().map(|(t, c)| (*t, c.0)).collect();
    for (trigger, carrier) in rides {
        let (Some(t), Some(c)) = (g.actors.get(trigger as usize), g.actors.get(carrier as usize)) else { continue };
        let Some(at) = insts.iter().find(|(i, _)| c.instances.contains(&i.index)).map(|(_, x)| x.translation()) else { continue };
        let Some(start) = vm.touch_ride.get_mut(&trigger).map(|r| *r.1.get_or_insert(at)) else { continue };
        let to = Vec3::from(t.position) + at - start;
        if vm.moved.get(&trigger).is_none_or(|was| was.distance(to) > 1e-3) {
            vm.moved.insert(trigger, to);
            if std::env::var_os("DH_SCRIPT_WORLD_LOG").is_some() {
                info!("script world: {} rides {} to {to:.2}", t.name, c.name);
            }
        }
    }
}

/// Limbs the scripts cut (`DisSeqAct_SeverLimb`: the Overseers' back alley).
fn scripted_severs(vm: Option<ResMut<Vm>>, npcs: Query<(Entity, &FromSpawner), With<Npc>>, mut severs: MessageWriter<crate::gore::SeverLimb>) {
    let Some(mut vm) = vm else { return };
    // (the pre-order packs' charms the Hound Pits' factories make, `DisSeqAct_SetBoneCharmEffect`
    // behind `DisSeqCond_IsDLCUnlocked` eDisDLC_01..04: not in this install, so never made)
    for (at, id) in std::mem::take(&mut vm.charm_effects) {
        info!("level scripts: bone charm effect {id} for the charm at {at:.1}");
    }
    if vm.severs.is_empty() {
        return;
    }
    let g = vm.g.clone();
    for (targets, joint, hide, eaten) in std::mem::take(&mut vm.severs) {
        let spawners: Vec<u32> = targets.iter().filter_map(|v| if let Val::Actor(a) = v { g.actors.get(*a as usize)?.spawner } else { None }).collect();
        for (e, from) in &npcs {
            if spawners.contains(&from.0) {
                severs.write(crate::gore::SeverLimb { npc: e, bone: joint.clone(), impulse: 80.0, eaten, hide });
            }
        }
    }
}

/// What spawners make, as the level and the scripts set them (`m_bAwareOfPlayerUponStartup`,
/// `SeqAct_ModifyProperty`): aware of Corvo from the start, already hunting him.
fn spawn_props(
    vm: Option<Res<Vm>>,
    level: Option<Res<crate::level::LevelInfo>>,
    mut npcs: Query<(&mut Npc, &FromSpawner), Added<Npc>>,
    player: Query<&Transform, With<crate::player::Player>>,
) {
    let pos = player.single().map(|t| t.translation).ok();
    for (mut npc, from) in &mut npcs {
        let mut aware = level.as_ref().and_then(|l| l.scene.spawners.get(from.0 as usize)).is_some_and(|s| s.aware);
        if let Some(props) = vm.as_ref().and_then(|v| v.spawn_props.get(&from.0)) {
            for (k, v) in props {
                if k.eq_ignore_ascii_case("m_bAwareOfPlayerUponStartup") {
                    aware = v.eq_ignore_ascii_case("true");
                }
            }
        }
        if aware && npc.alert == crate::npc::Alert::Unaware && !npc.is_down() {
            npc.alert = crate::npc::Alert::Combat;
            npc.awareness = 1.0;
            npc.last_seen = pos;
        } else if npc.alert == crate::npc::Alert::Unaware && !npc.is_down() {
            // the suspicion level it starts with (`m_SpawnAtSuspicionLevel`, at most Suspecting:
            // its brain's, not its attention, travel_decode)
            let start = level.as_ref().and_then(|l| l.scene.spawners.get(from.0 as usize)).and_then(|s| s.spawn_at.clone()).unwrap_or_default().to_ascii_lowercase();
            if start.contains("curious") || start.contains("suspect") || start.contains("search") || start.contains("alert") || start.contains("investig") || start.contains("combat") || start.contains("busted") {
                npc.suspecting = true;
            }
        }
    }
}

/// Characters dressed by the scripts (`DisSeqAct_NPCSetMaterials`: the Boyle sisters' red,
/// black and white): the parts whose material fills a named slot take the new one, or their
/// own back.
fn npc_materials(
    mut commands: Commands,
    vm: Option<ResMut<Vm>>,
    assets: Option<Res<crate::level::GameAssets>>,
    parts: Query<(Entity, &crate::npc::NpcPart, &ChildOf)>,
    parents: Query<&ChildOf>,
    npcs: Query<(&FromSpawner, Option<&crate::npc::NpcLook>), With<Npc>>,
) {
    let (Some(mut vm), Some(assets)) = (vm, assets) else { return };
    if vm.npc_materials.is_empty() {
        return;
    }
    let g = vm.g.clone();
    for (targets, op, set) in std::mem::take(&mut vm.npc_materials) {
        let spawners: Vec<u32> = targets.iter().filter_map(|v| if let Val::Actor(a) = v { g.actors.get(*a as usize)?.spawner } else { None }).collect();
        let Some(o) = g.ops.get(op as usize) else { continue };
        let list = |key: &str| -> Vec<(usize, u32)> {
            match o.props.get(key) {
                Some(KVal::List(l)) => l
                    .iter()
                    .filter_map(|e| match e {
                        KVal::List(p) => match (p.first(), p.get(1)) {
                            (Some(KVal::Int(s)), Some(KVal::Int(m))) => Some(((*s).max(0) as usize, *m as u32)),
                            _ => None,
                        },
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            }
        };
        let (body, head) = (list("body_mats"), list("head_mats"));
        let mut n = 0;
        for (pe, part, child) in parts.iter().filter(|(_, p, _)| p.lod == 0) {
            // the part's character: its visual's parent
            let Ok(root) = parents.get(child.parent()) else { continue };
            let Ok((from, look)) = npcs.get(root.parent()) else { continue };
            if !spawners.contains(&from.0) {
                continue;
            }
            let Some(Some(vis)) = assets.npc_types.get(part.npc_type as usize) else { continue };
            let Some(&(is_head, orig)) = vis.parts.mats.get(part.index as usize) else { continue };
            let (slots, news) = if is_head { (&vis.head_slots, &head) } else { (&vis.body_slots, &body) };
            let Some(&(_, new_id)) = news.iter().find(|(slot, _)| slots.get(*slot) == Some(&orig)) else { continue };
            // (undressed: back to what it wore, its own or the one it was given)
            let m = if set {
                assets.npc_mat_swaps.get(&new_id).cloned()
            } else {
                look.and_then(|l| l.mat(&assets, vis.parts.mats.get(part.index as usize))).or_else(|| vis.parts.parts.get(part.index as usize).map(|p| &p.1)).cloned()
            };
            if let Some(m) = m {
                let mut ec = commands.entity(pe);
                ec.try_remove::<(MeshMaterial3d<crate::ue3mat::Ue3Material>, MeshMaterial3d<crate::lightmap::WorldMaterial>)>();
                m.try_apply(&mut ec);
                n += 1;
            }
        }
        if std::env::var("DH_SCRIPT_WORLD_LOG").is_ok() {
            info!("level scripts: dressed {n} parts of spawners {spawners:?} ({})", if set { "set" } else { "cleared" });
        }
    }
}

/// The scripts' explosions (`DisSeqAct_TriggerExplosion`): the cooked blast where they say.
fn script_blasts(
    vm: Option<ResMut<Vm>>,
    mut blasts: MessageWriter<crate::gadgets::Explosion>,
    (mut fx, mut sfx, mut grenades, mut bolts): (
        MessageWriter<crate::particles::SpawnEffect>,
        MessageWriter<crate::audio::PostEvent>,
        MessageWriter<crate::gadgets::NpcGrenade>,
        MessageWriter<crate::tallboy::TallboyShot>,
    ),
) {
    let Some(mut vm) = vm else { return };
    for s in std::mem::take(&mut vm.projectiles) {
        if s.what.contains("grenade") {
            grenades.write(crate::gadgets::NpcGrenade::scripted(s.from, s.to, s.speed));
            if std::env::var_os("DH_NPC_LOG").is_some() {
                info!("scripts throw a grenade from {:.1} to {:.1} at {:.1} m/s", s.from, s.to, s.speed);
            }
            continue;
        }
        let bolt = crate::tallboy::Bolt::scripted(s.damage, s.speed, s.what.contains("flare"));
        bolts.write(crate::tallboy::TallboyShot { from: s.from, at: s.to, hit: true, source: Entity::PLACEHOLDER, bolt: Some(bolt) });
    }
    if vm.explosions.is_empty() {
        return;
    }
    let g = vm.g.clone();
    for (at, op) in std::mem::take(&mut vm.explosions) {
        let Some(o) = g.ops.get(op as usize) else { continue };
        let f = |k: &str| if let Some(KVal::Float(v)) = o.props.get(k) { *v } else { 0.0 };
        let radius = f("blast_radius").max(1.0);
        blasts.write(crate::gadgets::Explosion { at, radius, full: f("blast_full"), damage: f("blast_damage"), effect: "", player: None, kind: crate::gameplay::HitKind::Explosion, silent: false });
        if let Some(KVal::Int(e)) = o.props.get("blast_effect") {
            fx.write(crate::particles::SpawnEffect { system: Some(*e as u32), ..crate::particles::SpawnEffect::at("", at) });
        }
        if let Some(KVal::Str(s)) = o.props.get("blast_sound").filter(|s| !matches!(s, KVal::Str(x) if x.is_empty())) {
            sfx.write(crate::audio::PostEvent::named(s, Some(at)));
        }
    }
}

/// The behaviour a character's brain runs now, as the original names its classes: the one in
/// the highest of its slots taken (`EAISlot`: Preserve 16 a blast or a plague cloud escaped,
/// Escape 15 panic, Awe 14 Corvo's magic, Alert 13 an alarm run, Combat 11 its own combat,
/// Engage 8 rats, React 7 a remark, Distraction 6 / Perform 4 a scene, Search 5, Notice 3 its
/// enemy faced, Idle 0 its patrol or the scripts' search), decoded for this rewrite (0x00B17100).
/// Searching starts on the step up to investigating, of a search or a fight of its own;
/// noticing, on the step to turning to face, both of its enemy only (0x00B24D00).
fn behavior_of(n: &Npc, held: bool, distracted: bool, reacting: bool, swarmed: bool, lineage: &[String]) -> Option<&'static str> {
    let of = |s: &str| lineage.iter().any(|l| l.to_ascii_lowercase().contains(s));
    if n.is_down() || n.mode == Mode::Choked {
        return None;
    }
    Some(if n.escape.is_some() {
        "DisBehaviorEscapeExplosion"
    } else if n.plague_escape.is_some() {
        "DisBehaviorEscapePlague"
    } else if n.mode == Mode::Flee {
        "DisBehaviorPanic"
    } else if n.magic_react.is_some() {
        "DisBehaviorMagicResponse"
    } else if n.alarm_run.is_some() {
        "DisBehaviorTriggerAlarm"
    } else if n.mode == Mode::Combat {
        // (its type's own: the brain lists one combat class, matched exactly; LIKELY by lineage)
        if of("eliteguard") {
            "DisBehaviorCombatEliteGuard"
        } else if of("tallboy") {
            "DisBehaviorTallBoyCombat"
        } else if of("hmaster") {
            "DisBehaviorOverseerHMasterCombat"
        } else if of("musical") {
            "DisBehaviorMusicalCombat"
        } else if of("overseer") {
            "DisBehaviorOverseerCombat"
        } else if of("assassin") {
            "DisBehaviorAssassinCombat"
        } else if of("wolfhound") {
            "DisBehaviorCombatWolfhound"
        } else if of("thug") {
            "DisBehaviorThugCombat"
        } else if of("guard") {
            "DisBehaviorCombatCityGuard"
        } else {
            "DisBehaviorCombatMelee"
        }
    } else if swarmed || n.rat_help.is_some() {
        // (the Lord Regent's and the elite guards' brains list the elite guard's)
        if of("pwn_eliteguard_mtbase") {
            "DisBehaviorCombatRatSwarmEliteGuard"
        } else {
            "DisBehaviorCombatRatSwarm"
        }
    } else if reacting {
        "DisBehaviorReact"
    } else if distracted {
        // (a distractor's go-to and scene: `DisBehaviorInteract`, slot Distraction)
        "DisBehaviorInteract"
    } else if held {
        "DisBehaviorSoiree"
    } else if n.mode == Mode::Investigate || n.mode == Mode::Search && !n.scripted_search {
        // (the people's brains list the one that searches where it stands, LIKELY)
        if n.kind == crate::npc::Kind::Civilian {
            "DisBehaviorStationarySearch"
        } else {
            "DisBehaviorSearch"
        }
    } else if n.hostile() && n.attn_level == 2 {
        "DisBehaviorNotice"
    } else if n.mode == Mode::Search {
        "DisBehaviorPatrolSearch"
    } else if n.patrol.on {
        "DisBehaviorPatrol"
    } else {
        return None;
    })
}

/// The brain's slot a behaviour takes (`EAISlot`, its tweak's `m_DesignatedSlot`).
fn slot_of(behavior: &'static str) -> u8 {
    match behavior.trim_start_matches("DisBehavior") {
        "EscapeExplosion" => 16,
        "Panic" => 15,
        "MagicResponse" => 14,
        "TriggerAlarm" => 13,
        "EscapePlague" => 9,
        s if s.contains("RatSwarm") => 8,
        s if s.contains("Combat") => 11,
        "React" => 7,
        "Interact" => 6,
        "Search" | "StationarySearch" => 5,
        "Soiree" => 4,
        "Notice" => 3,
        _ => 0,
    }
}

/// What each character's brain ran last, for `behaviors`: the behaviour, its lineage, when a
/// swarm was last on it, and a reaction or a scene something more pressing cut into (let go:
/// neither resumes, vslot 94).
#[derive(Default)]
struct BrainWas {
    current: std::collections::HashMap<Entity, Option<&'static str>>,
    lineage: std::collections::HashMap<Entity, Vec<String>>,
    swarmed: std::collections::HashMap<Entity, f32>,
    dropped: std::collections::HashMap<Entity, (bool, bool)>,
}

/// Characters' behaviours as the original names them, for `DisSeqEvent_BehaviorStarted`: each
/// time one becomes its brain's current behaviour (`DishonoredAIBehavior` Start, 0x00AF7670):
/// a fresh start, or one resumed once what cut in has ended (a patrol after each fright, a
/// search after a fight). Once only is the event's own `MaxTriggerCount`.
fn behaviors(
    vm: Option<ResMut<Vm>>,
    level: Option<Res<LevelInfo>>,
    time: Res<Time>,
    mut swarms: MessageReader<crate::swarm::SwarmOn>,
    npcs: Query<(Entity, &Npc, Has<crate::npc::ScriptedAnim>, Has<crate::distraction::Distracted>, Has<crate::possession::Possessed>)>,
    cine: Res<Cinematic>,
    mut was: Local<BrainWas>,
) {
    let now = time.elapsed_secs();
    for s in swarms.read() {
        was.swarmed.insert(s.0, now);
    }
    let Some(mut vm) = vm else { return };
    vm.calls.clear();
    for (e, n, held, distracted, possessed) in &npcs {
        if !was.lineage.contains_key(&e) {
            was.lineage.insert(e, crate::campaign::lineage(level.as_deref(), &n.pawn));
        }
        let swarmed = was.swarmed.get(&e).is_some_and(|t| now - t < 0.4);
        // (what would take it from a scene; a cinematic's own go on whatever they feel)
        if let Some(&a) = vm.spawner_actor.get(&n.spawner) {
            let slot = match behavior_of(n, false, false, n.reacting > 0.0, swarmed, &was.lineage[&e]) {
                _ if n.go.as_ref().is_some_and(|g| g.firm) => 17,
                _ if cine.on => 0,
                b => b.map_or(0, slot_of),
            };
            vm.calls.insert(
                a,
                crate::kismet::Call {
                    slot,
                    reels: !cine.on && (n.stagger > 0.0 || n.hit_react > 0.0 && !n.small_hit),
                    taken: n.is_down() || n.mode == Mode::Choked || n.caught.is_some() || n.pulled.is_some() || n.knock.is_some() || n.flying || n.floored || possessed,
                    comply: n.arms.scene_comply,
                },
            );
        }
        let (react_gone, scene_gone) = was.dropped.get(&e).copied().unwrap_or_default();
        let (mut react_gone, mut scene_gone) = (react_gone && n.reacting > 0.0, scene_gone && held);
        let b = behavior_of(n, held && !scene_gone, distracted, n.reacting > 0.0 && !react_gone, swarmed, &was.lineage[&e]);
        let prev = was.current.insert(e, b).flatten();
        if prev != b {
            react_gone |= prev == Some("DisBehaviorReact");
            scene_gone |= prev == Some("DisBehaviorSoiree");
            if let Some(b) = b {
                if std::env::var("DH_NPC_LOG").is_ok() {
                    info!("behaviour: {} starts {b}", n.name);
                }
                vm.behavior_started(n.spawner, b);
            }
        }
        was.dropped.insert(e, (react_gone, scene_gone));
    }
}

/// The scripts turn Corvo's view to something (`DisSeqAct_PlayerTrackTarget`): there over the
/// blend time, then let go, or, held till stopped, no farther off it than its freedom
/// (`m_bHoldUntilStopped`, `m_fRotationFreedomYaw`, `_Pitch`, as roshan's r614/blink research
/// decoded them; before, held fast on it till stopped, or for good).
fn player_track(vm: Option<ResMut<Vm>>, time: Res<Time<Real>>, mut player: Query<(&Transform, &mut crate::player::Player)>, npcs: Query<(&FromSpawner, &Transform, Option<&crate::npc::NpcRig>), With<Npc>>, joints: Query<&GlobalTransform>) {
    let Some(mut vm) = vm else { return };
    let Some(track) = &vm.player_track else { return };
    let Ok((t, mut p)) = player.single_mut() else { return };
    let at = track.target.iter().find_map(|v| match v {
        Val::Actor(a) => vm.g.actors.get(*a as usize).map(|ka| match ka.spawner.and_then(|s| npcs.iter().find(|(f, ..)| f.0 == s)) {
            // (the bone it names, wherever he sits or kneels: Coldridge's other assassin)
            Some((_, nt, rig)) => track
                .bone
                .as_deref()
                .and_then(|b| rig?.joint(b))
                .and_then(|j| joints.get(j).ok())
                .map_or(nt.translation + Vec3::Y * 0.7, |j| j.translation()),
            None => Vec3::from(ka.position),
        }),
        _ => None,
    });
    let Some(at) = at else { return };
    if track.t == 0.0 && std::env::var_os("DH_SCRIPT_WORLD_LOG").is_some() {
        let body = track.target.iter().find_map(|v| if let Val::Actor(a) = v { vm.g.actors.get(*a as usize)?.spawner } else { None }).and_then(|s| npcs.iter().find(|(f, ..)| f.0 == s)).map(|(_, nt, _)| nt.translation);
        info!("script world: the view turns to {at:.2} (bone {:?}, its body at {body:.2?})", track.bone);
    }
    let eye = t.translation + Vec3::Y * p.eye_height;
    let to = at - eye;
    if to.length() < 0.2 {
        return;
    }
    let yaw = (-to.x).atan2(-to.z);
    let pitch = (to.y / to.with_y(0.0).length().max(1e-3)).atan();
    let off = |a: f32, b: f32| (a - b + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    let Some(track) = vm.player_track.as_mut() else { return };
    let (y0, p0) = *track.from.get_or_insert((p.yaw, p.pitch));
    track.t += time.delta_secs();
    let k = (track.t / track.blend.max(0.05)).min(1.0);
    if k < 1.0 {
        let k = k * k * (3.0 - 2.0 * k);
        p.yaw = y0 + off(yaw, y0) * k;
        p.pitch = p0 + (pitch - p0) * k;
    } else if track.hold {
        let [y, x] = track.free.map(f32::to_radians);
        p.yaw = yaw + off(p.yaw, yaw).clamp(-y, y);
        p.pitch = pitch + (p.pitch - pitch).clamp(-x, x);
    } else {
        (p.yaw, p.pitch) = (yaw, pitch);
        vm.player_track = None;
    }
}

/// Characters marked to vanish (`DisSeqAct_NPCMarkForVanish`) go once Corvo hasn't seen them
/// for a while (`m_fOffscreenTimeRequired`, 8 s); the scripts hear "Vanished".
#[derive(Component)]
pub struct Vanishing {
    pub op: u32,
    pub unseen: f32,
}

fn vanish_unseen(
    mut commands: Commands,
    vm: Option<ResMut<Vm>>,
    time: Res<Time>,
    mut npcs: Query<(Entity, &Npc, &FromSpawner, &Transform, Option<&mut Vanishing>)>,
    cam: Query<&GlobalTransform, With<crate::player::PlayerCamera>>,
) {
    let Some(mut vm) = vm else { return };
    let g = vm.g.clone();
    for (targets, op, mark) in std::mem::take(&mut vm.vanish) {
        let sp: Vec<u32> = targets.iter().filter_map(|v| if let Val::Actor(a) = v { g.actors.get(*a as usize).and_then(|a| a.spawner) } else { None }).collect();
        for (e, _, f, _, _) in &npcs {
            if sp.contains(&f.0) {
                if mark {
                    commands.entity(e).try_insert(Vanishing { op, unseen: 0.0 });
                } else {
                    commands.entity(e).try_remove::<Vanishing>();
                }
            }
        }
    }
    let Ok(c) = cam.single() else { return };
    let (eye, fwd) = (c.translation(), c.forward().as_vec3());
    let dt = time.delta_secs();
    for (e, n, _, t, v) in &mut npcs {
        let Some(mut v) = v else { continue };
        let need = vm.g.ops.get(v.op as usize).and_then(|o| o.props.get("m_fOffscreenTimeRequired")).and_then(|p| if let KVal::Float(f) = p { Some(*f) } else { None }).unwrap_or(8.0);
        let to = t.translation + Vec3::Y * 0.8 - eye;
        // (nor nearer than it's to be, `m_fRequiredDistance`)
        let own = |k: &str| vm.g.ops.get(v.op as usize).and_then(|o| o.props.get(k)).cloned();
        let near = matches!(own("m_fRequiredDistance"), Some(KVal::Float(d)) if to.length() < d * 0.01);
        let seen = near || to.length() < 40.0 && to.normalize_or_zero().dot(fwd) > 0.5;
        // (not while fighting or searching, unless that's no matter: `m_bRespectSearchAndCombat`)
        let busy = matches!(n.mode, Mode::Combat | Mode::Search) && !matches!(own("m_bRespectSearchAndCombat"), Some(KVal::Bool(false)));
        v.unseen = if seen || busy { 0.0 } else { v.unseen + dt };
        if v.unseen >= need {
            let op = v.op;
            commands.entity(e).try_despawn();
            vm.signal(op, 1);
        }
    }
}

/// A character the scripts have following someone with its eyes: Corvo (`None`) or a
/// spawner's character.
#[derive(Component)]
pub struct Tracking(pub Option<u32>, pub bool, pub (u8, f32));

fn track_targets(
    mut commands: Commands,
    mut trackers: Query<(Entity, &Tracking, &mut Npc)>,
    spots: Query<(&FromSpawner, &Transform)>,
    player: Query<&Transform, With<crate::player::Player>>,
    time: Res<Time>,
) {
    let ppos = player.single().map(|t| t.translation).ok();
    let down: std::collections::HashSet<u32> = trackers.iter().filter(|(_, _, n)| n.is_down()).map(|(_, _, n)| n.spawner).collect();
    for (e, tr, mut n) in &mut trackers {
        if n.is_down() {
            commands.entity(e).try_remove::<(Tracking, crate::npc::SceneLook)>();
            continue;
        }
        let at = match tr.0 {
            None => ppos.map(|p| p + Vec3::Y * 0.6),
            Some(s) => spots.iter().find(|(f, _)| f.0 == s && !down.contains(&s)).map(|(_, t)| t.translation + Vec3::Y * 0.6),
        };
        if let Some(at) = at {
            use crate::npc::SceneLook;
            commands.entity(e).try_insert(SceneLook { part: tr.2 .0, speed: tr.2 .1, ..SceneLook::on(tr.0.unwrap_or(SceneLook::CORVO), at) });
            // (turning to them where it stands, `m_UseFaceTo`, once they are well to its side)
            let free = tr.1 && !n.staged && n.go.is_none() && n.target.is_none() && matches!(n.mode, Mode::Idle) && n.velocity.with_y(0.0).length() < 0.1;
            if let Some((_, t)) = spots.get(e).ok().filter(|_| free) {
                let to = at - t.translation;
                let off = ((-to.x).atan2(-to.z) - n.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                if off.abs() > 50f32.to_radians() {
                    n.yaw += off.clamp(-4.0 * time.delta_secs(), 4.0 * time.delta_secs());
                }
            }
        }
    }
}

/// Those the scripts sent somewhere and are done with it (`npc::GoTo`): their op told; there for
/// good at a route's point, they walk that route from it (the brain's home actor, our reading).
fn went(vm: Option<ResMut<Vm>>, mut done: MessageReader<crate::npc::Went>) {
    let Some(mut vm) = vm else {
        done.clear();
        return;
    };
    for w in done.read() {
        if let (1, Some(a), Some(me)) = (w.out, w.nav_point, vm.actor_of(w.spawner)) {
            vm.ai_fx.push(AiFx::Patrol { targets: vec![Val::Actor(me)], start: Some(a), stop: false });
        }
        vm.went(w.op, w.spawner, w.out);
    }
}

/// Those the scripts have following someone keep up with them; the psychic always know where
/// Corvo is (and set on him, but for while a cinematic holds him).
/// One whose leader is killed or knocked out follows no more: its op's "Failed" (our reading, as
/// the maps have it: Timsh's guest and the Overseers go back to their patrols).
fn follow_and_sense(vm: Option<ResMut<Vm>>, mut npcs: Query<(&mut Npc, &Transform, &FromSpawner)>, player: Query<&Transform, (With<crate::player::Player>, Without<Npc>)>, cine: Res<Cinematic>) {
    let ppos = player.single().map(|t| t.translation).ok();
    let down: Vec<u32> = npcs.iter().filter(|(n, _, _)| n.is_down()).map(|(_, _, f)| f.0).collect();
    let mut failed: Vec<u32> = Vec::new();
    let leaders: Vec<(u32, Vec3)> = npcs.iter().filter(|(n, _, _)| !n.is_down()).map(|(_, t, f)| (f.0, t.translation)).collect();
    for (mut n, t, _) in &mut npcs {
        if n.is_down() {
            continue;
        }
        if let Some((_, op)) = n.follow.filter(|(who, _)| down.contains(who)) {
            n.follow = None;
            n.target = None;
            if !failed.contains(&op) {
                failed.push(op);
            }
        }
        if let Some((who, _)) = n.follow.filter(|_| n.go.is_none()) {
            let lead = if who == u32::MAX { ppos } else { leaders.iter().find(|l| l.0 == who).map(|l| l.1) };
            if let Some(l) = lead {
                if n.mode != Mode::Combat {
                    n.target = if l.distance(t.translation) > 2.2 { Some(l) } else { None };
                }
            }
        }
        if n.psychic {
            if let Some(p) = ppos {
                n.last_seen = Some(p);
                if n.mode != Mode::Combat && n.hostile() && !cine.spared() {
                    n.alert = crate::npc::Alert::Combat;
                    n.set_mode(Mode::Combat);
                }
            }
        }
    }
    if let Some(mut vm) = vm.filter(|_| !failed.is_empty()) {
        // (a save's, from maps cooked otherwise since)
        for op in failed.into_iter().filter(|op| (*op as usize) < vm.g.ops.len()).collect::<Vec<_>>() {
            vm.signal(op, 2);
        }
    }
}

fn nearest(points: &[[f32; 3]], at: Vec3) -> usize {
    points.iter().enumerate().min_by(|a, b| Vec3::from(*a.1).distance(at).total_cmp(&Vec3::from(*b.1).distance(at))).map(|x| x.0).unwrap_or(0)
}

/// What a script hands Corvo: its pickup's contents (cooked onto the op), logged as a pickup.
fn give_pickup(props: &std::collections::BTreeMap<String, KVal>, data: &crate::gamedata::Data, attrs: &crate::gamedata::Attrs, stats: &mut PlayerStats, plog: &mut crate::pickuplog::PickupLog, vm: &mut Vm) {
    let s = |k: &str| match props.get(k) {
        Some(KVal::Str(v)) => v.clone(),
        _ => String::new(),
    };
    let int = |k: &str| match props.get(k) {
        Some(KVal::Int(v)) => *v,
        _ => 0,
    };
    let path = s("m_pPickup");
    let name = path.rsplit('.').next().unwrap_or("").to_string();
    let lname = name.to_ascii_lowercase();
    // a tutorial (`DisTweaks_AbstractItemPickupNote`'s `m_TutorialNote`): its note kept to read
    // again from the pause menu's help, and read now with the journal's key while the scripts'
    // message to (`Press GBA_Journal to view ...`) is up
    if let Some(KVal::Str(id)) = props.get("pickup_tutorial") {
        crate::tutorials::received(stats, id);
        return;
    }
    if name.ends_with("Tutorial_PickUp") {
        return;
    }
    // (an item bringing its own: the rewire tool's)
    if let Some(KVal::Str(item)) = props.get("pickup_item") {
        if let Some(id) = data.0.item_tutorials.get(item.rsplit('.').next().unwrap_or(item)).cloned() {
            crate::tutorials::received(stats, &id);
        }
    }
    if let Some(KVal::Bool(mana)) = props.get("pickup_elixir") {
        if stats.give_elixirs(*mana, 1, attrs.elixir_capacity(*mana)) > 0 {
            plog.add(s("pickup_label"), None);
        }
        return;
    }
    let mut gave = false;
    if let Some(KVal::Int(health)) = props.get("pickup_food_health") {
        stats.eat_food((*health).max(0) as f32, attrs.food_heal_bonus);
        return;
    }
    if let Some(KVal::List(ammo)) = props.get("pickup_ammo") {
        for a in ammo {
            if let KVal::List(p) = a {
                if let (Some(KVal::Int(ty)), Some(KVal::Int(n))) = (p.first(), p.get(1)) {
                    let max = (*n).max(0) as u32;
                    let min = match p.get(2) { Some(KVal::Int(min)) => (*min).max(0) as u32, _ => max };
                    let amount = crate::gadgets::roll_ammo_amount(min, max);
                    let (label, added) = crate::gadgets::give_ammo(stats, attrs, *ty as u8, amount);
                    if added > 0 { plog.add(format!("{label} +{added}"), crate::pickuplog::ammo_icon(*ty as u8)); }
                    gave = true;
                }
            }
        }
    }
    if gave {
        return;
    }
    let coins = matches!(props.get("pickup_coins"), Some(KVal::Bool(true))) || lname.contains("coin") || lname.contains("ingot");
    if coins {
        // its quantity, else the value in its name (`Ingot_100_twk`)
        let n = Some(int("pickup_quantity")).filter(|q| *q > 0).map(|q| q as u32).or_else(|| name.split('_').filter_map(|p| p.parse::<u32>().ok()).last()).unwrap_or(10);
        stats.coins += n;
        stats.coins_found += n;
        plog.add(format!("Coins +{n}"), Some("Money_Small"));
    } else if lname.contains("rune") {
        stats.runes += 1;
        stats.runes_found += 1;
        plog.add("Rune", Some("Rune_Small"));
    } else if lname.contains("bonecharm") {
        stats.bone_charms += 1;
        stats.charms_found += 1;
        plog.add("Bone Charm", Some("BoneCharms_Small"));
    } else {
        // an item for the inventory (an invitation), or a thing to carry
        let item = s("pickup_item");
        if !item.is_empty() {
            vm.campaign_fx.push(crate::campaign::CampaignFx::AbstractItem(item, 1));
        }
        *stats.items.entry(name.clone()).or_default() += 1;
        let label = s("pickup_label");
        if !label.is_empty() {
            plog.add(label, None);
        }
    }
}

/// A character begging on its knees for the scripts (`DisSeqAct_AIDoSimpleBehaviors` Beg:
/// `Empty_Beg_Kneeling_In`, its loop until aborted, `_Out`); its own mind waits meanwhile.
#[derive(Component, Default)]
pub struct Begging {
    pub stop: bool,
    phase: u8,
}

pub fn beg(mut commands: Commands, mut q: Query<(Entity, &mut Begging, &mut crate::anim::Animator, &Npc)>) {
    for (e, mut b, mut a, n) in &mut q {
        let clip = |a: &crate::anim::Animator, names: &[&str]| a.lib.first(names);
        // (gone down, or no such clips: back to itself)
        let done = n.is_down() || clip(&a, &["Empty_Beg_Kneeling_In"]).is_none();
        match b.phase {
            _ if done => {
                commands.entity(e).try_remove::<(Begging, crate::npc::ScriptedAnim)>();
            }
            0 => {
                if let Some(c) = clip(&a, &["Empty_Beg_Kneeling_In"]) {
                    a.restart(c, false, 1.0, 0.25);
                }
                commands.entity(e).try_insert(crate::npc::ScriptedAnim);
                b.phase = 1;
            }
            1 if a.finished() || b.stop => {
                if let Some(c) = clip(&a, &["Empty_Beg_Kneeling_Loop"]) {
                    a.restart(c, true, 1.0, 0.2);
                }
                b.phase = 2;
            }
            2 if b.stop => {
                if let Some(c) = clip(&a, &["Empty_Beg_Kneeling_Out", "Empty_Beg_Kneeling_Out_Down"]) {
                    a.restart(c, false, 1.0, 0.2);
                }
                b.phase = 3;
            }
            3 if a.finished() => {
                commands.entity(e).try_remove::<(Begging, crate::npc::ScriptedAnim)>();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A death the scripts ignore goes unnoticed by everyone, or only by those named; a save
    /// keeps it.
    #[test]
    fn ignored_deaths_by_everyone_or_the_named() {
        let mut o = SpawnerOverrides::default();
        o.ignored_deaths.insert(1, Vec::new());
        o.ignored_deaths.insert(2, vec![7]);
        assert!(o.death_ignored(1, Some(9)) && o.death_ignored(1, None));
        assert!(o.death_ignored(2, Some(7)) && !o.death_ignored(2, Some(8)) && !o.death_ignored(2, None));
        assert!(!o.death_ignored(3, Some(7)));
        let mut back = SpawnerOverrides::default();
        back.load(serde_json::from_value(serde_json::to_value(o.save()).unwrap()).unwrap());
        assert!(back.death_ignored(2, Some(7)));
        let old: OverridesSave = serde_json::from_str(r#"{"senses":[],"min_health":[],"stance":[]}"#).unwrap();
        assert!(old.ignored_deaths.is_empty());
    }
}
