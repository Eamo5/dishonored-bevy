//! AI barks: what NPCs say as their situation changes, from the dialog hooks of their voice
//! (`scene.barks`, cooked from `DisDialogVoiceData` + `DisDialogTree`): noticing something,
//! spotting the player, getting hurt, dying, losing the target, muttering on patrol...

use crate::audio::{event_length, PostEvent};
use std::collections::HashMap;
use crate::gameplay::{HitKind, PlayerStats};
use crate::level::LevelInfo;
use crate::npc::{Alert, Mode, Npc};
use crate::player::Player;
use crate::GameState;
use bevy::prelude::*;

pub struct BarksPlugin;

impl Plugin for BarksPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Subtitle>()
            .init_resource::<BarkMan>()
            .init_resource::<BarkMemory>()
            .add_systems(Update, (npc_barks, bark_effects).chain().run_if(in_state(GameState::InGame)));
    }
}

/// A line said with its subtitle (`DisSubtitle`), the HUD's to choose among.
#[derive(Message, Clone, Debug)]
pub struct Subtitle {
    pub text: String,
    pub secs: f32,
    /// it comes before what's said around (an audiograph's words); empty, its words stop
    pub priority: bool,
    /// who says it (none: heard everywhere), its voice radius (m, `m_fVoiceRadius`) and
    /// whether a main subtitle (`m_bMainSubtitle`: the barks are mostly not, and
    /// `SubtitlesMode_Dialogs` leaves those out)
    pub by: Option<Entity>,
    pub radius: f32,
    pub main: bool,
}

impl Subtitle {
    /// words heard everywhere (the Heart's, a recording's)
    pub fn heard(text: String, secs: f32) -> Self {
        Subtitle { text, secs, priority: false, by: None, radius: 0.0, main: true }
    }
}

/// Per-NPC bark bookkeeping.
#[derive(Component)]
pub struct BarkState {
    alert: Alert,
    down: bool,
    health: f32,
    /// next combat taunt / idle mutter
    next_chatter: f32,
    victory: bool,
    /// the last bark asked for (its count)
    bark_seen: u32,
    /// its clip when last seen, and how far in (the clip's cued lines between then and now)
    clip: Option<(crate::anim::ClipId, f32)>,
    /// down, its cry held for its clip to cue it (else said when this runs out), and once
    /// it has cried
    dying: Option<(f32, &'static [&'static str])>,
    cried: bool,
    /// seconds since it last spoke
    since: f32,
    /// what it was doing, burning, heading for a bell, a grenade by it (for the hooks of
    /// their changes)
    mode: Mode,
    burning: bool,
    alarm: bool,
    grenade: bool,
    /// falling, aiming its pistol, the gesture last seen (its count), and how long since a
    /// projectile last struck it
    falling: bool,
    aiming: bool,
    /// a body found, a death seen, suspecting (as last seen)
    saw_body: bool,
    suspecting: bool,
    witnessed_death: bool,
    /// since it last stood easy: it has seen Corvo (it hunts him), it has gone to look
    hunted: bool,
    looked: bool,
    /// how long it has fought Corvo out of its reach, and whether it has this fight
    stuck: f32,
    was_stuck: bool,
    /// how long its fight has lasted (its `COMBAT_LOST` only after `m_fMinTimeInCombatForCombatLostBark`)
    fought: f32,
    /// a taunt due, said once it can speak
    taunt: bool,
    /// begging: time to its next plea
    beg: f32,
    /// a blow under way, its attention's level (as last seen)
    swinging: bool,
    attn: u8,
    act_seen: u32,
    shot: f32,
    /// the dead walls, pylons and towers it has remarked on (`security::Devices`' list)
    broken_seen: Vec<usize>,
}

/// A guard this near (m) one of its walls, pylons or towers gone dead remarks on it.
const BROKEN_REACH: f32 = 5.0;
/// A character says nothing of its rounds till this long after anything else took it (s: the
/// patrol's and the guard's `m_fBarkInhibitionDuration`).
const BARK_INHIBITION: f32 = 12.0;
/// The hooks someone else coming near sets off: a friend or not (`DisConv_Hook_Distance`), and
/// one of its side on its rounds (`DisConv_Hook_SuspicionDist`).
const PASSING: [&str; 3] = ["FRIEND_APPROACHES", "NEUTRAL_APPROACHES", "PATROL_MISC_GROUP"];

/// The barks' manager (`DisConvGlobalMan`, as roshan's r614/blink research decoded it): each
/// frame's requests, by fire group and by whether the speaker is near (loud) or far (quiet),
/// go out by weight (the nearest first) while their group and all the lines at once have room,
/// the most important groups first; the rest are dropped, none waits.
#[derive(Resource, Default)]
struct BarkMan {
    /// lines playing
    firing: Vec<Firing>,
    /// a group's list (group, quiet) shut until then (s: its `m_fMinTimeBetweenFiring` after one
    /// of its lines ends)
    locked: HashMap<(u8, bool), f32>,
    /// when a speaker may say a hook again (its row's refire, a random time between its two)
    next: HashMap<(Entity, String), f32>,
    /// how near someone was to a speaker when its hook last looked (speaker, the other, which of
    /// `PASSING`)
    near: HashMap<(Entity, Entity, u8), f32>,
}

/// A line playing: its speaker, fire group, list, whether Corvo set it off (its initiator),
/// its hook's flags, and when it ends.
struct Firing {
    who: Entity,
    group: u8,
    quiet: bool,
    corvo: bool,
    flags: u32,
    until: f32,
    /// a conversation it led to: its speaker's spawner, playing as long as that does
    talk: Option<u32>,
}

/// A bark asked for this frame: its speaker and the hook its voices have (each voice, the level's
/// own first, and the hook's index), the fire group, list, initiator (another character, or
/// Corvo), flags and refire of the hook, how far it is, and what the walk needs.
struct Request {
    who: Entity,
    hooks: Vec<(u32, usize)>,
    with: Option<usize>,
    group: u8,
    quiet: bool,
    corvo: bool,
    flags: u32,
    refire: [f32; 2],
    d: f32,
    out: Option<usize>,
}

/// Hook flags: it interrupts its speaker's line, and none interrupts it.
const INTERRUPTS: u32 = 0x2;
const NOT_INTERRUPTIBLE: u32 = 0x4;

/// Falling this fast (m/s down) is a fall worth a cry.
const FALL_SPEED: f32 = -6.0;
/// A weeper's barks as it follows or weeps (`DisTweaks_AIBehavior_Weep`'s `m_fFollowingBark_Min`
/// / `_Max`, `m_fStandStillWeepingBark_Min` / `_Max`).
const WEEP_BARK: [f32; 2] = [2.0, 5.0];

/// Others of its side within this (m) make a character's lines its group's
/// (`m_eBarkToPlayWhenGrouped`: `COMBAT_THREAT_GROUP`, `COMBAT_LOST_GROUP`,
/// `SEARCH_STOPHUNTING_GROUP`), as far as a fight spreads.
const GROUP_REACH: f32 = 10.0;

/// The hooks whose lines carry a cry for help to the others of the speaker's side (25 m,
/// `m_BattleLoudness`), and those that carry a search request (25 m, `m_SearchLoudness`): the
/// native dialog-hook table's flags 8 and 0x20 (0x01471D0C, decoded for this rewrite).
const HELP_HOOKS: [&str; 44] = [
    "SEARCH_FIND_ENEMY", "COMBAT_THREAT", "COMBAT_THREAT_VERSUS", "COMBAT_THREAT_GROUP", "COMBAT_THREAT_OFFSCREEN", "COMBAT_RANGED_BEGIN", "COMBAT_HELP", "COMBAT_TAUNT_WITH_GESTURE",
    "COMBAT_ATTACK", "COMBAT_BIG_ATTACK", "COMBAT_ATTACK_RATSWARM", "COMBAT_BLIND_ATTACK", "COMBAT_DYING", "COMBAT_OUCH_SMALL", "COMBAT_OUCH_BIG", "COMBAT_IMMOLATED", "COMBAT_BEGGING",
    "COMBAT_HELP_FOUND", "PANIC_START", "PANIC_START_RATSWARM", "FLEEING", "PANIC_NOWHERE_TO_HIDE", "ALARM_GO_TO_RING_ALARM", "ALARM_GO_TO_RING_ALARM_OTHER", "FALLING", "UNREACH_TAUNT",
    "UNREACH_BELOW", "UNREACH_GIVEUP", "UNREACH_GIVEUP_WITHGROUP", "UNREACH_SEEK_ALLIES", "UNREACH_THROW_STONE", "UNREACH_RANGED_THREAT", "WEEP_NOTICED_TARGET", "WEEP_FOLLOWING",
    "WEEP_STAND_STILL_WEEPING", "COMBAT_OVS_MELEE_RUSH", "COMBAT_OVS_GRENADE_FLUSH", "COMBAT_OVS_GRENADE_COLLATERAL", "COMBAT_OVS_GRENADE_ALLIES", "COMBAT_OVS_GRENADE_JUMPAWAY",
    "COMBAT_OVS_COORDCHARGE_ANNOUNCE", "COMBAT_OVS_COORDCHARGE_TRIGGER", "COMBAT_THUG_SCRAMBLE", "ATTENTION_SAW_OTHER_ATTACK",
];
const SEARCH_HOOKS: [&str; 4] = ["SEARCH", "SEARCH_GROUP", "ATTENTION_INVESTIGATE", "ATTENTION_TRACKTARGET_BEGIN"];

/// The output a hook node takes for what its speaker knows (`DisConv_Hook_<class>`, as roshan's
/// r614/blink research decoded them): a suspicion level's (`SuspicionLevel`, `SuspicionDist`)
/// by whether it suspects anything, a notice's (`Notice`) by whether it saw or heard; others
/// all their lines.
/// A dialog hook's name from the data (a character's brain's lines: `NOTICE_ALLY_BETRAYAL_WARNING`)
/// kept for its bark requests, each name once.
pub fn hook_name(name: &str) -> &'static str {
    static NAMES: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut names = NAMES.lock().unwrap();
    if let Some(n) = names.iter().find(|n| **n == name) {
        return n;
    }
    let n: &'static str = Box::leak(name.to_string().into_boxed_str());
    names.push(n);
    n
}

/// The output of a distraction's hook (`DisConv_Hook_Distraction`) for where the speaker stopped
/// (the distractor's name and category): its first link naming that distractor, or naming none
/// and its category. None: the hook can't start (most distractors have no category, and the
/// guards speak only of the art and of a table searched).
fn distraction_output(bark: &dhcook::format::BarkHook, (name, category): (&str, &str)) -> Option<usize> {
    bark.links.iter().position(|(actor, cat)| if actor.is_empty() { !cat.is_empty() && cat.eq_ignore_ascii_case(category) } else { actor.eq_ignore_ascii_case(name) })
}

fn hook_output(class: &str, npc: &Npc) -> Option<usize> {
    match class {
        "SuspicionLevel" | "SuspicionDist" => Some(npc.suspecting as usize),
        // (seen; heard, an anomaly or a danger: `DHN_Visual`, `_Aural_Anomaly`, `_Aural_Danger`,
        // as roshan's r614/blink research decoded 0x00cac450)
        "Notice" => Some(if npc.sees_player { 0 } else if npc.heard_danger { 2 } else { 1 }),
        _ => None,
    }
}

/// Others of its side within this (m) hear a character's call for help (`COMBAT_HELP`: a cry
/// for help carries 15 m).
const HELP_REACH: f32 = 15.0;

/// A begging civilian pleads again every this long (s).
const BEG_BARK: [f32; 2] = [5.0, 9.0];

/// How long a fight must have lasted for its loss to be told (s: the city guards' combat
/// `m_fMinTimeInCombatForCombatLostBark`).
const COMBAT_LOST_AFTER: f32 = 2.0;

/// Fighting Corvo out of its reach this long (s) brings its first taunt, then again each this
/// long (the `UNREACH` hooks' refire, 8 s).
const UNREACH_AFTER: f32 = 2.0;
const UNREACH_EVERY: f32 = 8.0;

/// A sighting nearer than this share of a character's sight is a near one
/// (`DisTweaks_AIBrain.m_fVisualDetectionRatioNear`: `SEARCH_NEAR_VDETECTION`).
const VISUAL_NEAR: f32 = 0.3;

/// How far a character sees (its focused cone's reach, m), else 30 m.
fn sight_range(level: &LevelInfo, npc: &Npc) -> f32 {
    npc.npc_type.and_then(|i| level.scene.npc_types.get(i as usize)).and_then(|t| t.sight.as_ref()).map(|s| s.inner[1]).filter(|r| *r > 0.0).unwrap_or(30.0)
}

/// What the barks' graphs remember: their random and in-turn branches' states (by voice, hook
/// and node; by speaker too for a turn that isn't global) and when each speaker last passed a
/// time limit.
#[derive(Resource, Default)]
pub struct BarkMemory {
    branches: HashMap<(u32, usize, usize, Option<Entity>), crate::kismet::BranchState>,
    passed: HashMap<(Option<Entity>, u32, usize, usize), f32>,
    /// what this frame's barks came to besides their lines, the scripts' to act on: the
    /// speaker's spawner and what
    came: Vec<(u32, Came)>,
    /// a voice's hook as the first voice speaking the same tree has it: their graphs are the one,
    /// and what counts for whoever speaks it is kept under that
    shared: HashMap<(u32, usize), (u32, usize)>,
}

/// What a bark's graph came to besides a line.
enum Came {
    /// an output of its tree (object path): its name
    Output(String, String),
    /// a story flag set
    Flag(String),
    /// a conversation of its tree with the one who set it off (its spawner): the tree's path, the
    /// conversation's
    Talk(String, String, Option<u32>),
}

/// What a bark's graph says.
#[derive(Debug, PartialEq, Clone)]
enum Said {
    Line(usize),
    Talk(String),
    /// its walk given up to the character's next tree
    Fallback,
    Nothing,
}

/// Who speaks a bark, as its graph asks: whether it suspects anything, its story group, its
/// tweaks, how it stands to a fight, its faction, how it takes Corvo, and its script actor.
struct Speaker<'a> {
    e: Entity,
    suspicious: bool,
    group: &'a str,
    tweaks: &'a [String],
    status: u8,
    faction: &'a str,
    relation: u8,
    actor: Option<u32>,
}

/// Another character who set a bark off, as its graph asks (none: Corvo).
#[derive(Clone, Default)]
struct SetOff<'a> {
    group: &'a str,
    tweaks: &'a [String],
    faction: &'a str,
    possessed: bool,
    /// how the speaker takes it: 0 an ally, 1 neither, 2 an enemy
    relation: u8,
}

/// Someone standing about, for the barks others set off.
struct Stander {
    e: Entity,
    at: Vec3,
    faction: String,
    fighting: bool,
    /// on its rounds or standing guard, unaware
    calm: bool,
    group: String,
    npc_type: Option<u32>,
    spawner: u32,
}

/// The line a bark's graph says now, walked from its output `out` as the original walks a
/// hook's graph: weighted random and in-turn branches as the conversations' are, the speaker's
/// suspicion, who it is (the one who set it off being Corvo, or what he possesses),
/// time limits, the story's state. Its voice and hook are `key`. The outputs and flags it comes
/// to on the way go into `raised` (flags as `Came::Flag`, outputs with no tree yet); the time
/// limits passed count only once it says something.
#[allow(clippy::too_many_arguments)]
fn walk_bark(bark: &dhcook::format::BarkHook, key: (u32, usize), out: usize, by: &Speaker, with: Option<&SetOff>, vm: Option<&crate::kismet::Vm>, mem: &mut BarkMemory, raised: &mut Vec<Came>, now: f32) -> Said {
    let mut passed = Vec::new();
    let said = follow_bark(bark, key, out, by, with, vm, mem, raised, &mut passed, now).unwrap_or(Said::Nothing);
    if matches!(said, Said::Line(_) | Said::Talk(_)) || !raised.is_empty() {
        mem.passed.extend(passed.into_iter().map(|k| (k, now)));
    }
    said
}

#[allow(clippy::too_many_arguments)]
fn follow_bark(bark: &dhcook::format::BarkHook, key: (u32, usize), out: usize, by: &Speaker, with: Option<&SetOff>, vm: Option<&crate::kismet::Vm>, mem: &mut BarkMemory, raised: &mut Vec<Came>, passed: &mut Vec<(Option<Entity>, u32, usize, usize)>, now: f32) -> Option<Said> {
    use dhcook::format::{BarkStep, KBranch};
    let &Speaker { e, suspicious, group, tweaks, status, faction, relation, actor } = by;
    let mut node = *bark.roots.get(out)?;
    for _ in 0..64 {
        let n = bark.nodes.get(usize::try_from(node).ok()?)?;
        let k = match &n.step {
            BarkStep::Line(i) => return Some(Said::Line(*i as usize)),
            BarkStep::Conversation(c) => return Some(Said::Talk(c.clone())),
            BarkStep::Fallback => return Some(Said::Fallback),
            BarkStep::Output(name) => {
                raised.push(Came::Output(String::new(), name.clone()));
                n.outs.iter().position(|o| *o >= 0)?
            }
            BarkStep::SetFlag(f) => {
                raised.push(Came::Flag(f.clone()));
                n.outs.iter().position(|o| *o >= 0)?
            }
            BarkStep::Darkness(level) => crate::kismet::darkness_branch(vm.map(|v| v.darkness).unwrap_or(0), *level),
            BarkStep::Branch(b @ (KBranch::Random { .. } | KBranch::Sequential { .. } | KBranch::Shuffled { .. })) => {
                let owner = matches!(b, KBranch::Sequential { global: false, .. } | KBranch::Shuffled { global: false, .. }).then_some(e);
                let st = mem.branches.entry((key.0, key.1, node as usize, owner)).or_default();
                crate::kismet::pick_turn(b, st, false)?
            }
            // (the speaker's own tweaks: its character's, the first matching entry's way, else the
            // last)
            BarkStep::Branch(KBranch::Tweaks { initiator: false, tweaks: list }) => list.iter().position(|(t, exact)| if *exact { tweaks.first() == Some(t) } else { tweaks.contains(t) }).unwrap_or(list.len()),
            // (how it stands to a fight, and its faction: its own)
            BarkStep::Branch(KBranch::CombatStatus) => status as usize,
            // (how it takes Corvo, set off by him or asked of the player: two of the same, allies)
            BarkStep::Branch(KBranch::Relationship { a, b }) => if a == b || (*a != 0 && *b != 0) { 0 } else { with.filter(|_| *a == 1 || *b == 1).map(|w| w.relation).unwrap_or(relation) as usize },
            // (another character set it off: who that one is)
            BarkStep::Branch(KBranch::Possessed { initiator: true }) if with.is_some() => with.is_some_and(|w| w.possessed) as usize,
            BarkStep::Branch(KBranch::Tweaks { initiator: true, tweaks: list }) if with.is_some() => {
                let own = with.map(|w| w.tweaks).unwrap_or(&[]);
                list.iter().position(|(t, exact)| if *exact { own.first() == Some(t) || own.last() == Some(t) } else { own.contains(t) }).unwrap_or(list.len())
            }
            BarkStep::Branch(KBranch::Faction { initiator: true, factions }) if with.is_some() => {
                let own = with.map(|w| w.faction).unwrap_or("");
                factions.iter().position(|f| !own.is_empty() && f.eq_ignore_ascii_case(own)).unwrap_or(factions.len())
            }
            BarkStep::Branch(KBranch::Faction { initiator: false, factions }) => factions.iter().position(|f| !faction.is_empty() && f.eq_ignore_ascii_case(faction)).unwrap_or(factions.len()),
            // (the story's state: a flag, a conversation had, a task; what Corvo holds; not so
            // without the scripts)
            BarkStep::Branch(b) => vm.and_then(|v| v.condition(b, actor)).unwrap_or(0),
            BarkStep::Suspicion => suspicious as usize,
            BarkStep::StoryGroup { initiator, groups } => {
                // (the one who set it off: Corvo, in no group unless he possesses something)
                let who = match with.filter(|_| *initiator) {
                    Some(w) => w.group,
                    None if *initiator => vm.and_then(|v| v.player_group.as_deref()).unwrap_or(""),
                    None => group.rsplit('.').next().unwrap_or(""),
                };
                groups.iter().position(|g| !who.is_empty() && g == who).unwrap_or(groups.len())
            }
            BarkStep::TimeLimit(secs) | BarkStep::TimeLimitOwn(secs) => {
                let at = (matches!(n.step, BarkStep::TimeLimitOwn(_)).then_some(e), key.0, key.1, node as usize);
                if mem.passed.get(&at).is_some_and(|t| now - t <= *secs) {
                    1
                } else {
                    passed.push(at);
                    0
                }
            }
            BarkStep::Pass => n.outs.iter().position(|o| *o >= 0)?,
        };
        node = *n.outs.get(k)?;
        if node < 0 {
            return None;
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn npc_barks(
    mut commands: Commands,
    time: Res<Time>,
    level: Option<Res<LevelInfo>>,
    stats: Res<PlayerStats>,
    mut man: ResMut<BarkMan>,
    player: Query<&Transform, With<Player>>,
    mut npcs: Query<(Entity, &Npc, &Transform, Option<&mut BarkState>, Option<&crate::anim::Animator>, Option<&crate::npc::NpcAnim>, Has<crate::audio::Speaking>, Option<&crate::distraction::Distracted>)>,
    mut out: MessageWriter<PostEvent>,
    mut subs: MessageWriter<Subtitle>,
    data: Res<crate::gamedata::Data>,
    burning: Query<(), With<crate::powers::Ignite>>,
    mut hits: MessageReader<crate::gameplay::NpcHit>,
    (mut memory, vm, mut calls, devices, possession): (ResMut<BarkMemory>, Option<Res<crate::kismet::Vm>>, MessageWriter<crate::npc::AllyCall>, Res<crate::security::Devices>, Res<crate::possession::Possession>),
) {
    let Some(level) = level else { return };
    let Ok(pt) = player.single() else { return };
    let dt = time.delta_secs();
    let now = time.elapsed_secs();
    let rules = &data.0.bark_rules;
    // (game data from before the manager's rules: the tweak's own figures)
    let max_d = if rules.max_distance > 0.0 { rules.max_distance } else { 50.0 };
    let loud_d = if rules.loud_distance > 0.0 { rules.loud_distance } else { 20.0 };
    // lines ended: their groups' lists shut a while (a conversation's when it is over)
    let talking = vm.as_ref().map(|v| v.conversing()).unwrap_or_default();
    let mut ended = Vec::new();
    man.firing.retain(|f| {
        let on = f.until > now || f.talk.is_some_and(|s| talking.contains(&s));
        if !on {
            ended.push((f.group, f.quiet));
        }
        on
    });
    for (g, q) in ended {
        if let Some(wait) = rules.groups.get(g as usize).map(|r| r.min_between).filter(|w| *w > 1e-4) {
            man.locked.insert((g, q), now + wait);
        }
    }
    let mut requests: Vec<Request> = Vec::new();
    let log = std::env::var("DH_AUDIO_LOG").is_ok();
    let trace = std::env::var("DH_BARK_TRACE").is_ok();
    // (who a bolt or bullet struck this frame)
    let shot: Vec<Entity> = hits.read().filter(|h| matches!(h.kind, HitKind::Bolt | HitKind::Bullet | HitKind::ExplosiveBullet | HitKind::ExplosiveBolt)).map(|h| h.npc).collect();
    // (who stands where, for the barks said in a group: those of one side within reach)
    let standing: Vec<Stander> = npcs
        .iter()
        .filter(|(_, n, ..)| !n.is_down())
        .map(|(e, n, t, ..)| Stander {
            e,
            at: t.translation,
            faction: n.faction.clone(),
            fighting: n.alert == Alert::Combat,
            calm: n.alert == Alert::Unaware && matches!(n.mode, Mode::Idle | Mode::Patrol | Mode::Return),
            group: n.story_group.rsplit('.').next().unwrap_or("").to_string(),
            npc_type: n.npc_type,
            spawner: n.spawner,
        })
        .collect();
    // (and the bodies: dead or knocked out)
    let bodies: Vec<(Vec3, bool)> = npcs.iter().filter(|(_, n, ..)| n.is_down()).map(|(_, n, t, ..)| (t.translation, n.mode == Mode::Dead)).collect();
    for (e, npc, t, state, anim, clips, speaking, distracted) in &mut npcs {
        let Some(mut st) = state else {
            if log {
                info!("bark voice {} ({}, {} at {:.1}): {:?}", npc.name, npc.pawn, npc.faction, t.translation, npc.voice.and_then(|v| level.scene.barks.get(v as usize)).map(|v| &v.name));
            }
            commands.entity(e).try_insert(BarkState {
                alert: npc.alert,
                down: npc.is_down(),
                health: npc.health,
                next_chatter: 8.0 + rand::random::<f32>() * 20.0,
                victory: false,
                bark_seen: npc.bark_req.0,
                clip: None,
                dying: None,
                cried: false,
                since: 10.0,
                mode: npc.mode,
                burning: false,
                alarm: false,
                grenade: false,
                falling: false,
                aiming: false,
                saw_body: npc.saw_body,
                suspecting: npc.suspecting,
                witnessed_death: npc.witnessed_death,
                hunted: false,
                looked: false,
                stuck: 0.0,
                was_stuck: false,
                fought: 0.0,
                taunt: false,
                beg: 0.0,
                swinging: false,
                attn: npc.attn_level,
                act_seen: npc.act.1,
                shot: 10.0,
                broken_seen: Vec::new(),
            });
            continue;
        };
        // (the level's own voice for it first, then its everyday one)
        let voices: Vec<(u32, &dhcook::format::BarkVoice)> = [npc.level_voice, npc.voice].into_iter().flatten().filter_map(|v| Some((v, level.scene.barks.get(v as usize)?))).collect();
        if voices.is_empty() {
            continue;
        }
        st.next_chatter -= dt;
        st.since += dt;
        st.shot = if shot.contains(&e) { 0.0 } else { st.shot + dt };
        // (a weeper turning on him starts its following barks' clock)
        if npc.arms.plague.is_some() && npc.alert == Alert::Combat && st.alert != Alert::Combat {
            st.next_chatter = st.next_chatter.min(WEEP_BARK[1]);
        }
        let d = t.translation.distance(pt.translation);
        let grouped = standing.iter().any(|s| s.e != e && s.faction == npc.faction && s.at.distance(t.translation) < GROUP_REACH);
        // (others of its side within call: not yet fighting, or fighting already)
        let allies = |fighting: bool| standing.iter().any(|s| s.e != e && s.faction == npc.faction && s.fighting == fighting && s.at.distance(t.translation) < HELP_REACH);
        // fighting Corvo out of its reach: no way to him over the navigation mesh (him up on a
        // ledge or a roof, or down where it can't follow; the original's reachability, a path
        // to him, as roshan's r614/blink research read it). Its taunts come after a moment and
        // then each `UNREACH` refire (8 s)
        let no_way = npc.nav.points.is_empty() && npc.nav.goal.is_some_and(|g| g.distance(pt.translation) < 1.0);
        let unreachable = npc.mode == Mode::Combat && npc.sees_player && no_way && (pt.translation.y - t.translation.y).abs() > 1.2;
        st.beg = if npc.caught.is_some() { st.beg - dt } else { 0.0 };
        let stuck_was = st.stuck;
        st.stuck = if unreachable { st.stuck + dt } else { 0.0 };
        let beat = |x: f32| (x - UNREACH_AFTER).div_euclid(UNREACH_EVERY);
        st.taunt = unreachable && (st.taunt || st.stuck >= UNREACH_AFTER && beat(stuck_was) != beat(st.stuck));
        st.was_stuck |= st.stuck >= UNREACH_AFTER;
        // the line its clip cues as it passes it (`DishonoredNotify_FireDialogHook`)
        let mut cued: Option<String> = None;
        // (a cry its clip has still to cue)
        let mut cry_coming = false;
        let cry = |h: &str| h == "COMBAT_DYING" || h == "COMBAT_BACKSTABBED";
        if let (Some(anim), Some(clips)) = (anim, clips) {
            if let Some(p) = anim.current() {
                let from = match st.clip {
                    Some((c, t0)) if c == p.clip && t0 <= p.t => t0,
                    _ => -1.0,
                };
                cued = clips.clip_hooks(p.clip).iter().find(|(at, _)| *at > from && *at <= p.t).map(|(_, h)| h.clone());
                cry_coming = clips.clip_hooks(p.clip).iter().any(|(at, h)| *at > p.t && cry(h));
                st.clip = Some((p.clip, p.t));
            }
        }
        // (one cry a death)
        if cued.as_deref().is_some_and(|h| cry(h) && st.cried) {
            cued = None;
        }
        let one: [&str; 1];
        // (hooks to try in order: the first its voice has)
        let mut want: Option<&[&str]> = None;
        // (the hook node's output, where the moment decides it)
        let mut out_hint: Option<usize> = None;
        let down = npc.is_down();
        if !down {
            st.cried = false;
        }
        if down && !st.down {
            // (the clip may cue it: else said shortly)
            let stealth = st.health > 0.0 && st.alert != Alert::Combat;
            if npc.mode == Mode::Dead && !stealth {
                st.dying = Some((0.35, &["COMBAT_DYING"]));
            } else if npc.mode == Mode::Dead && st.shot < 0.5 {
                // (unaware, a bolt or bullet: `COMBAT_STEALTHKILL_PROJECTILE`)
                st.dying = Some((0.35, &["COMBAT_STEALTHKILL_PROJECTILE", "COMBAT_BACKSTABBED"]));
            } else if npc.mode == Mode::Dead {
                st.dying = Some((0.35, &["COMBAT_BACKSTABBED"]));
            }
        }
        if let Some(h) = cued.as_deref().filter(|h| st.dying.is_some() || !(h.starts_with("COMBAT_OUCH") && st.since < 1.5)) {
            // its clip's own line, in time with it
            st.cried |= cry(h) || st.dying.is_some();
            st.dying = None;
            one = [h];
            want = Some(&one);
        } else if let Some((left, hooks)) = st.dying {
            if left - dt <= 0.0 && !cry_coming {
                st.dying = None;
                st.cried = true;
                want = Some(hooks);
            } else {
                st.dying = Some((left - dt, hooks));
            }
        } else if down {
        } else if npc.bark_req.0 != st.bark_seen {
            // a bark asked for (a shove's "personal space")
            st.bark_seen = npc.bark_req.0;
            // (an ally's call answered: the voices that have no answer of their own to it answer
            // the one to an ally who saw, or who heard, `SEARCH_VDETECTION_FROM_ALLY` /
            // `_ADETECTION_`: 59 of the 173 with those have no `SEARCH_FROM_ALLY`, and kept quiet)
            want = Some(match npc.bark_req.1 {
                "SEARCH_FROM_ALLY" => &["SEARCH_FROM_ALLY", "SEARCH_VDETECTION_FROM_ALLY", "SEARCH_ADETECTION_FROM_ALLY"],
                // (a voice without a cry for a wall's kill has its others for a death seen)
                "NOTICE_DEATH_BY_WOL" => &["NOTICE_DEATH_BY_WOL", "SEARCH_WITNESS_DEATH", "COMBAT_SURPRISED"],
                _ => std::slice::from_ref(&npc.bark_req.1),
            });
        } else if !down && npc.health < st.health - 0.5 {
            let big = st.health - npc.health >= npc.arms.big_hit;
            want = Some(if big { &["COMBAT_OUCH_BIG", "COMBAT_OUCH_SMALL"] } else { &["COMBAT_OUCH_SMALL", "COMBAT_OUCH_BIG"] });
        } else if !down && !npc.grounded && npc.velocity.y < FALL_SPEED && !st.falling {
            // falling (`FALLING`: off a ledge, thrown)
            want = Some(&["FALLING"]);
        } else if !down && npc.act.1 != st.act_seen && npc.act.0 == 8 {
            // stamping on a rat (`PATROL_ATTACK_RATSINGLE`)
            want = Some(&["PATROL_ATTACK_RATSINGLE"]);
        } else if !down && npc.aim.is_some() && !st.aiming {
            // drawing a bead on him (`COMBAT_RANGED_BEGIN`)
            want = Some(&["COMBAT_RANGED_BEGIN"]);
        } else if !down && burning.contains(e) && !st.burning {
            // set alight (`COMBAT_IMMOLATED`)
            want = Some(&["COMBAT_IMMOLATED"]);
        } else if !down && npc.mode == Mode::Flee && st.mode != Mode::Flee {
            // a civilian starting to run (`PANIC_START`, `FLEEING`)
            want = Some(&["PANIC_START", "FLEEING"]);
        } else if !down && npc.caught.is_some() && st.beg <= 0.0 {
            // a civilian caught, on its knees, pleading (`COMBAT_BEGGING`: "Help me!")
            st.beg = BEG_BARK[0] + rand::random::<f32>() * (BEG_BARK[1] - BEG_BARK[0]);
            want = Some(&["COMBAT_BEGGING", "PANIC_START"]);
        } else if !down && npc.alarm_run.is_some() && !st.alarm {
            // off to ring the alarm (`ALARM_GO_TO_RING_ALARM`)
            want = Some(&["ALARM_GO_TO_RING_ALARM", "ALARM_HEAR_AND_RESPOND"]);
        } else if !down && npc.hostile() && !st.grenade && npc.escape.is_some() {
            // a grenade by it, making off (`ESCAPE_IMPENDING_EXPLOSION`)
            want = Some(&["ESCAPE_IMPENDING_EXPLOSION"]);
        } else if !down && npc.suspecting && !st.suspecting && npc.hostile() {
            // come to suspect (`DDH_ESCALATE_SUSPICION_LEVEL`, as its brain steps up)
            want = Some(&["ESCALATE_SUSPICION_LEVEL"]);
        } else if !down && npc.carry_bark.is_some() {
            // Corvo seen carrying a body, by one not his enemy (`DDH_NOTICE_CARRYING_*_CORPSE`,
            // as its relation to the body: none of the shipped voices has lines for them)
            want = Some(match npc.carry_bark {
                Some(0) => &["NOTICE_CARRYING_ALLY_CORPSE"],
                Some(1) => &["NOTICE_CARRYING_NEUTRAL_CORPSE"],
                _ => &["NOTICE_CARRYING_ENEMY_CORPSE"],
            });
        } else if !down && npc.magic_bark.is_some() {
            // Corvo's magic witnessed (`magic`: its reaction): gone from where it saw him, else
            // seen (`DDH_MAGIC_DISAPPEARED`, `DDH_MAGIC_WITNESSED`)
            want = Some(if npc.magic_bark == Some(true) { &["MAGIC_DISAPPEARED", "MAGIC_WITNESSED"] } else { &["MAGIC_WITNESSED"] });
        } else if !down && st.taunt {
            // Corvo out of its reach (`UNREACH_TAUNT`, `UNREACH_BELOW`, `COMBAT_CANT_REACH`),
            // asked for until it goes out
            want = Some(&["UNREACH_TAUNT", "UNREACH_BELOW", "COMBAT_CANT_REACH"]);
        } else if !down && npc.witnessed_death && !st.witnessed_death && !npc.saw_body {
            // a death before its eyes (`SEARCH_WITNESS_DEATH`)
            want = Some(&["SEARCH_WITNESS_DEATH"]);
        } else if !down && npc.saw_body && !st.saw_body {
            // a body found (`SEARCH_DETECT_CORPSE`: its `Hook_DeathMode` way for a dead one, or
            // one knocked out), the one it goes to
            let at = npc.target.unwrap_or(t.translation);
            let dead = bodies.iter().min_by(|a, b| a.0.distance(at).total_cmp(&b.0.distance(at))).is_none_or(|b| b.1);
            out_hint = Some(if dead { 0 } else { 1 });
            want = Some(if npc.witnessed_death { &["SEARCH_WITNESS_DEATH", "SEARCH_DETECT_CORPSE"][..] } else { &["SEARCH_DETECT_CORPSE"][..] });
        } else if !down && npc.alert == Alert::Combat && st.alert == Alert::Combat && npc.mode == Mode::Combat && matches!(st.mode, Mode::Search | Mode::Investigate) {
            // found again while searching (`SEARCH_FIND_ENEMY`)
            want = Some(&["SEARCH_FIND_ENEMY", "COMBAT_THREAT"]);
        } else if !down && npc.alert == Alert::Suspicious && npc.mode == Mode::Investigate && st.mode != Mode::Investigate {
            // off to look (a guard says what set it off: Corvo seen near or far, by
            // `m_fVisualDetectionRatioNear` of its sight, or heard; others
            // `ATTENTION_INVESTIGATE`)
            let near = d < VISUAL_NEAR * sight_range(&level, &npc);
            want = Some(match (npc.hostile(), npc.sees_player) {
                (true, true) if near => &["SEARCH_NEAR_VDETECTION", "ATTENTION_INVESTIGATE", "ATTENTION_NOTICE_BEGIN"],
                (true, true) => &["SEARCH_FAR_VDETECTION", "ATTENTION_INVESTIGATE", "ATTENTION_NOTICE_BEGIN"],
                // (heard: a danger, a blast or a shot, its own startled word first,
                // `SEARCH_ADETECTION_DANGER`: "What the... !", 174 voices, none said before)
                (true, false) if npc.heard_danger => &["SEARCH_ADETECTION_DANGER", "SEARCH_ADETECTION", "ATTENTION_INVESTIGATE", "ATTENTION_NOTICE_BEGIN"],
                (true, false) => &["SEARCH_ADETECTION", "ATTENTION_INVESTIGATE", "ATTENTION_NOTICE_BEGIN"],
                _ => &["ATTENTION_INVESTIGATE", "ATTENTION_NOTICE_BEGIN"],
            });
        // (a fight that lasted at least the city guards' `m_fMinTimeInCombatForCombatLostBark`, 2 s;
        // before, one lost at once said it too)
        } else if !down && st.mode == Mode::Combat && npc.mode == Mode::Search && npc.alert == Alert::Combat && st.fought >= COMBAT_LOST_AFTER {
            // the fight lost him (it goes on looking, its alarm held): after he got out of its
            // reach `UNREACH_GIVEUP`, else `COMBAT_LOST` (with others of its side about, their
            // group's)
            want = Some(match (st.was_stuck, grouped) {
                (true, true) => &["UNREACH_GIVEUP_WITHGROUP", "UNREACH_GIVEUP", "COMBAT_LOST_GROUP", "COMBAT_LOST"],
                (true, false) => &["UNREACH_GIVEUP", "COMBAT_LOST", "COMBAT_LOST_GROUP"],
                (false, true) => &["COMBAT_LOST_GROUP", "COMBAT_LOST"],
                (false, false) => &["COMBAT_LOST", "COMBAT_LOST_GROUP"],
            });
        } else if !down && npc.alert != st.alert {
            want = match (st.alert, npc.alert) {
                (Alert::Unaware, Alert::Suspicious) => Some(&["ATTENTION_NOTICE_BEGIN", "NOTICE_SUSPICIOUS_ACTIVITY", "ATTENTION_HEADTRACK", "ATTENTION_TRACKTARGET_BEGIN"]),
                // (a weeper's voice has only its own: `WEEP_NOTICED_TARGET`)
                (Alert::Unaware, Alert::Combat) => Some(&["COMBAT_SURPRISED", "COMBAT_THREAT", "WEEP_NOTICED_TARGET"]),
                // (with others of its side about, their group's lines first)
                // (joining a fight it can't see: `COMBAT_HELP_FOUND` with others of its side at it,
                // else `COMBAT_THREAT_OFFSCREEN`)
                (_, Alert::Combat) if !npc.sees_player && allies(true) => Some(&["COMBAT_HELP_FOUND", "COMBAT_THREAT_OFFSCREEN", "COMBAT_THREAT", "WEEP_NOTICED_TARGET"]),
                (_, Alert::Combat) if !npc.sees_player => Some(&["COMBAT_THREAT_OFFSCREEN", "COMBAT_THREAT", "COMBAT_THREAT_GROUP", "WEEP_NOTICED_TARGET"]),
                // (turning on him with others of its side about and not yet at it: a call for
                // help, `COMBAT_HELP`)
                (Alert::Suspicious, Alert::Combat) if allies(false) => Some(&["COMBAT_HELP", "COMBAT_THREAT_GROUP", "COMBAT_THREAT", "WEEP_NOTICED_TARGET"]),
                (_, Alert::Combat) if grouped => Some(&["COMBAT_THREAT_GROUP", "COMBAT_THREAT", "COMBAT_SURPRISED", "WEEP_NOTICED_TARGET"]),
                (_, Alert::Combat) => Some(&["COMBAT_THREAT", "COMBAT_THREAT_GROUP", "COMBAT_SURPRISED", "WEEP_NOTICED_TARGET"]),
                // (the search after a fight given up: `SEARCH_STOPHUNTING`, its group's among
                // others, else going back, `COMBAT_GOING_HOME`)
                (Alert::Combat, _) if grouped => Some(&["SEARCH_STOPHUNTING_GROUP", "SEARCH_STOPHUNTING", "COMBAT_GOING_HOME"]),
                (Alert::Combat, _) => Some(&["SEARCH_STOPHUNTING", "COMBAT_GOING_HOME", "SEARCH_STOPHUNTING_GROUP"]),
                // (a notice that came to nothing: `ATTENTION_NOTICE_END`)
                // giving up: on a body found `SEARCH_GIVEUP_POSTCORPSE`, on Corvo seen
                // `SEARCH_STOPHUNTING` (its group's among others), on a sound looked into
                // `SEARCH_MUSTHAVEBEENARAT`, a glance `ATTENTION_NOTICE_END`
                (Alert::Suspicious, Alert::Unaware) if st.saw_body => Some(&["SEARCH_GIVEUP_POSTCORPSE", "SEARCH_STOPHUNTING", "ATTENTION_NOTICE_END"]),
                (Alert::Suspicious, Alert::Unaware) if st.hunted && grouped => Some(&["SEARCH_STOPHUNTING_GROUP", "SEARCH_STOPHUNTING", "ATTENTION_NOTICE_END", "COMBAT_GOING_HOME"]),
                (Alert::Suspicious, Alert::Unaware) if st.hunted => Some(&["SEARCH_STOPHUNTING", "ATTENTION_NOTICE_END", "COMBAT_GOING_HOME"]),
                (Alert::Suspicious, Alert::Unaware) if st.looked => Some(&["SEARCH_MUSTHAVEBEENARAT", "ATTENTION_NOTICE_END", "SEARCH_STOPHUNTING"]),
                (Alert::Suspicious, Alert::Unaware) => Some(&["ATTENTION_NOTICE_END", "SEARCH_MUSTHAVEBEENARAT", "SEARCH_STOPHUNTING"]),
                _ => None,
            };
        } else if !down && npc.attn_level == 1 && st.attn == 0 && npc.alert == Alert::Unaware && matches!(npc.mode, Mode::Idle | Mode::Patrol | Mode::Return) {
            // its head turned by something (the head-tracking level begun, standing, on its
            // rounds or going back: `DisAISubProcessHeadTrackBark` of the idle, patrol and
            // scripted-move behaviours, our reading of its bark, `ATTENTION_HEADTRACK`: "Huh?")
            want = Some(&["ATTENTION_HEADTRACK"]);
        } else if !down && npc.mode == Mode::Search && st.mode != Mode::Search && npc.alert != Alert::Combat {
            // a search begun (`SEARCH`, its group's among others)
            want = Some(if grouped { &["SEARCH_GROUP", "SEARCH"] } else { &["SEARCH", "SEARCH_GROUP"] });
        } else if !down && npc.alert == Alert::Combat && stats.dead && !st.victory {
            st.victory = true;
            want = Some(&["COMBAT_VICTORY", "COMBAT_VICTORY_LOST_ALLIES"]);
        } else if !down && npc.attack_t.is_some() && !st.swinging && npc.arms.plague.is_none() {
            // a blow begun (its weapon's `m_AttackBark`: `COMBAT_ATTACK`)
            want = Some(&["COMBAT_ATTACK"]);
        } else if !down && npc.mode == Mode::Combat && npc.sees_player && npc.arms.plague.is_none() {
            // fighting him in its sight, its threats asked for all the while (the original's
            // combat barks sub-process) and paced by the manager: `COMBAT_THREAT`'s refire
            // 5-13 s, one threat at a time near and one far (its group's with others of its side
            // about)
            want = Some(if grouped { &["COMBAT_THREAT_GROUP", "COMBAT_THREAT"] } else { &["COMBAT_THREAT", "COMBAT_THREAT_GROUP"] });
        } else if !down && st.next_chatter <= 0.0 && npc.arms.plague.is_some() && npc.alert == Alert::Combat {
            // a weeper after him moans as it follows or weeps standing (`m_fFollowingBark`,
            // `m_fStandStillWeepingBark`: every 2-5 s)
            st.next_chatter = WEEP_BARK[0] + rand::random::<f32>() * (WEEP_BARK[1] - WEEP_BARK[0]);
            let moving = npc.velocity.with_y(0.0).length() > 0.3;
            want = Some(if moving { &["WEEP_FOLLOWING", "WEEP_MOAN"] } else { &["WEEP_STAND_STILL_WEEPING", "WEEP_MOAN"] });

        } else if let Some(dev) = (!down && npc.alert == Alert::Unaware && matches!(npc.mode, Mode::Patrol | Mode::Idle | Mode::Return))
            .then(|| devices.starved_near(t.translation, BROKEN_REACH))
            .flatten()
            .filter(|i| !st.broken_seen.contains(i))
        {
            // a guard come by one of its walls, pylons or towers gone dead, its tank taken or
            // spent: "Hm, the oil must be gone." (`DDH_NOTICE_BROKEN_STUFF`, 136 voices, none said
            // before; once a device, our reading of when)
            st.broken_seen.push(dev);
            want = Some(&["NOTICE_BROKEN_STUFF"]);
        }
        // someone come near it, on its rounds or standing guard: another of its side or allied,
        // or neither, a person Corvo is in among them ("You feelin' alright? You don't look so
        // good."), or one on its own rounds (`PATROL_MISC_GROUP`: two guards passing chat). Each
        // hook minds how near the other was when it last looked, and is asked as that one comes
        // within its reach
        let calm = !down && npc.alert == Alert::Unaware && matches!(npc.mode, Mode::Idle | Mode::Patrol | Mode::Return);
        if npc.arms.plague.is_none() && !calm {
            st.next_chatter = BARK_INHIBITION;
        }
        let mut with: Option<usize> = None;
        if want.is_none() && calm && d < max_d && npc.arms.plague.is_none() {
            // (the last its rounds' own: not looked for till those are its own again)
            let own = if st.next_chatter <= 0.0 { 3 } else { 2 };
            'passing: for (pi, hook) in PASSING.iter().enumerate().take(own) {
                if man.next.get(&(e, hook.to_string())).is_some_and(|at| *at > now) {
                    continue;
                }
                let Some(b) = voices.iter().find_map(|(_, v)| v.hooks.iter().find(|x| x.hook == *hook)) else { continue };
                let Some(edges) = b.near else { continue };
                for (oi, o) in standing.iter().enumerate().filter(|(_, o)| o.e != e && o.at.distance_squared(t.translation) < edges[2] * edges[2]) {
                    let relation = crate::npc::relation(Some(&level.scene), &npc.faction, &o.faction);
                    if relation == 2 || pi == 0 && relation != 1 || pi == 1 && relation == 1 || pi == 2 && !o.calm {
                        continue;
                    }
                    let linked = [0, 1, 2].map(|k| b.roots.get(k).is_some_and(|r| *r >= 0) || pi == 2);
                    let near = man.near.entry((e, o.e, pi as u8)).or_insert(f32::MAX);
                    let Some(k) = crate::kismet::approach_band(near, o.at.distance(t.translation), edges, linked) else { continue };
                    want = Some(std::slice::from_ref(&PASSING[pi]));
                    with = Some(oi);
                    if pi < 2 {
                        out_hint = Some(k);
                    }
                    break 'passing;
                }
            }
            // (else its own mutter, asked for all the while and paced by the manager:
            // `PATROL_MISC`'s refire, 5-12 s)
            if want.is_none() && st.next_chatter <= 0.0 {
                want = Some(&["PATROL_MISC"]);
            }
        }
        st.alert = npc.alert;
        st.swinging = npc.attack_t.is_some();
        st.attn = npc.attn_level;
        st.down = down;
        st.health = npc.health;
        st.mode = npc.mode;
        st.burning = burning.contains(e);
        st.alarm = npc.alarm_run.is_some();
        st.grenade = npc.escape.is_some();
        st.falling = !npc.grounded && npc.velocity.y < FALL_SPEED;
        st.saw_body = npc.saw_body;
        st.suspecting = npc.suspecting;
        st.witnessed_death = npc.witnessed_death;
        if npc.mode != Mode::Combat {
            st.was_stuck = false;
            st.fought = 0.0;
        } else {
            st.fought += dt;
        }
        if npc.alert == Alert::Unaware {
            st.hunted = false;
            st.looked = false;
        } else {
            st.hunted |= npc.sees_player;
            st.looked |= matches!(npc.mode, Mode::Investigate | Mode::Search);
        }
        st.aiming = npc.aim.is_some();
        st.act_seen = npc.act.1;
        // (Corvo in it: its brain, and its voice, out of it till he leaves; a host coughed and
        // muttered its patrol's chatter as he walked it)
        if possession.host == Some(e) {
            continue;
        }
        let Some(hooks) = want else { continue };
        // (the first of them a voice of its has: in the level's own for it, then its everyday one)
        let found = hooks.iter().find_map(|h| {
            let all: Vec<(u32, usize)> = voices.iter().filter_map(|(v, b)| Some((*v, b.hooks.iter().position(|x| x.hook == *h)?))).collect();
            let (v, i) = *all.first()?;
            Some((level.scene.barks[v as usize].hooks.get(i)?, all))
        });
        let Some((bark, all)) = found else {
            if trace {
                info!("bark trace {} {hooks:?}: its voice has none", npc.name);
            }
            continue;
        };
        let rule = rules.hooks.get(&bark.hook);
        let (group, flags, refire) = rule.map(|r| (r.group, r.flags, r.refire)).unwrap_or((0, 0x80, [1.0, 1.0]));
        let quiet = d >= loud_d;
        let corvo = npc.alert != Alert::Unaware;
        // asked for: not beyond the manager's reach, its group's list not shut, the hook's
        // refire passed for this speaker, the speaker free (its line ended, else this hook
        // interrupts one that may be), and its initiator's lines in the list within the cap
        let playing = man.firing.iter().find(|f| f.who == e);
        let free = match playing {
            Some(f) => flags & INTERRUPTS != 0 && f.flags & NOT_INTERRUPTIBLE == 0,
            // (mid-line in a conversation or the scripts: a conversation outranks a bark, which
            // takes the speaker only if it interrupts)
            None => !speaking && !talking.contains(&npc.spawner) || flags & INTERRUPTS != 0,
        };
        let shut = man.locked.get(&(group, quiet)).is_some_and(|until| *until > now);
        let again = man.next.get(&(e, bark.hook.clone())).is_some_and(|at| *at > now);
        let per_initiator = rules.groups.get(group as usize).map(|g| g.per_initiator[quiet as usize]).unwrap_or(-1);
        let crowded = corvo && per_initiator > 0 && man.firing.iter().filter(|f| f.group == group && f.quiet == quiet && f.corvo).count() as i32 >= per_initiator;
        if d > max_d || shut || again || !free || crowded {
            if trace {
                info!("bark trace {} {}: held (d {d:.0}, shut {shut}, again {again}, free {free}, crowded {crowded})", npc.name, bark.hook);
            }
            continue;
        }
        let out = if bark.class == "WitnessedMagic" && !bark.links.is_empty() {
            // (the magic seen: the hook's way for the power's component class, none for a power
            // it doesn't list; the guards say less of the swarm and the wind, one way in three)
            // (Daud's blink his Transversal Assault, `DisDLC06ActivePowerComponent_Transversal`)
            let daud = { let m = level.scene.name.to_ascii_lowercase(); m.starts_with("dlc06_") || m.starts_with("l_dlc07_") };
            let class = match npc.magic_power {
                Some(crate::powers::Power::BendTime) => "BendTime",
                Some(crate::powers::Power::Blink) if daud => "Transversal",
                Some(crate::powers::Power::Blink) => "Blink",
                Some(crate::powers::Power::DevouringSwarm) => "DevouringSwarm",
                Some(crate::powers::Power::Possess) => "Possess",
                Some(crate::powers::Power::Windblast) => "WindBlast",
                Some(crate::powers::Power::SummonAssassin) => "SummonAssassin",
                Some(crate::powers::Power::Pull) => "Pull",
                _ => "",
            };
            match bark.links.iter().position(|(c, _)| !class.is_empty() && c.ends_with(&format!("_{class}"))) {
                Some(k) => Some(k),
                None => {
                    if trace {
                        info!("bark trace {} {}: says nothing of {:?}", npc.name, bark.hook, npc.magic_power);
                    }
                    continue;
                }
            }
        } else if bark.class == "Distraction" {
            // (where it stopped: the distractor, and what it is)
            let at = distracted.and_then(|dz| level.scene.distractors.get(dz.d)).map(|x| (x.name.as_str(), if x.category.is_empty() { x.anim.strip_prefix("Distraction_").unwrap_or("") } else { x.category.as_str() }));
            match at.and_then(|at| distraction_output(bark, at)) {
                Some(k) => Some(k),
                None => {
                    if trace {
                        info!("bark trace {} {}: nothing to say of {at:?}", npc.name, bark.hook);
                    }
                    continue;
                }
            }
        } else {
            out_hint.or_else(|| hook_output(&bark.class, &npc))
        };
        requests.push(Request { who: e, hooks: all, with, group, quiet, corvo, flags, refire, d, out });
    }
    // the manager's turn: the groups from the most important down, near then far; each group's
    // requests by weight (nearer first, a little random), while the group has room (its cap
    // less its lines playing) and so does the whole (`m_MaxDialogHooksAtOnce`, unless the
    // group ignores it)
    let mut slots = rules.at_once.map(|n| if n > 0 { n } else { 5 });
    let mut fired: Vec<(Entity, String)> = Vec::new();
    for g in (0..rules.groups.len().max(1) as u8).rev() {
        for quiet in [false, true] {
            let cfg = rules.groups.get(g as usize);
            let cap = cfg.map(|c| c.per_group[quiet as usize]).unwrap_or(-1);
            let ignore = cfg.is_some_and(|c| c.ignore_global);
            let per_initiator = cfg.map(|c| c.per_initiator[quiet as usize]).unwrap_or(-1);
            let playing = man.firing.iter().filter(|f| f.group == g && f.quiet == quiet).count() as i32;
            let mut room = if cap < 1 { i32::MAX } else { cap - playing };
            if !ignore {
                slots[quiet as usize] -= playing;
            }
            let mut pending: Vec<(f32, usize)> = requests
                .iter()
                .enumerate()
                .filter(|(_, r)| r.group == g && r.quiet == quiet)
                .map(|(i, r)| (1.0 - (r.d / max_d).clamp(0.0, 1.0) + rand::random::<f32>() * rules.weight_rand, i))
                .collect();
            if room <= 0 || (slots[quiet as usize] < 1 && !ignore) || pending.is_empty() {
                if trace && !pending.is_empty() {
                    info!("bark trace: group {g} quiet {quiet}: {} held (room {room}, slots {})", pending.len(), slots[quiet as usize]);
                }
                continue;
            }
            pending.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (w, i) in pending {
                if room <= 0 || w < 1e-4 {
                    break;
                }
                room -= 1;
                let r = &requests[i];
                // (its initiator's lines in the list, those just gone out too)
                if r.corvo && per_initiator > 0 && man.firing.iter().filter(|f| f.group == g && f.quiet == quiet && f.corvo).count() as i32 >= per_initiator {
                    continue;
                }
                let Ok((e, npc, t, ..)) = npcs.get(r.who) else { continue };
                let hook_at = |(v, i): (u32, usize)| level.scene.barks.get(v as usize).and_then(|b| Some((b, b.hooks.get(i)?)));
                let Some(&first) = r.hooks.first() else { continue };
                let Some((mut voice, mut bark)) = hook_at(first) else { continue };
                let d = t.translation.distance(pt.translation);
                // the hook node's output for what it knows, walked to a line (or to nothing
                // said); without its graph, a line of that output's
                let out_k = r.out;
                let mut raised = Vec::new();
                let said = if bark.nodes.is_empty() && !bark.lines.is_empty() {
                    let pool: Vec<usize> = match out_k.and_then(|k| bark.by_output.get(k)).filter(|o| !o.is_empty()) {
                        Some(o) => o.iter().map(|i| *i as usize).filter(|i| *i < bark.lines.len()).collect(),
                        None => (0..bark.lines.len()).collect(),
                    };
                    if pool.is_empty() { Said::Nothing } else { Said::Line(pool[rand::random_range(0..pool.len())]) }
                } else {
                    let lineage = |t: Option<u32>| t.and_then(|i| level.scene.npc_types.get(i as usize)).map(|ty| ty.lineage.as_slice()).unwrap_or(&[]);
                    let tweaks = lineage(npc.npc_type);
                    // (`eDisConvCombatStatus`: fighting, noticing, panicking, else)
                    let status = match npc.mode {
                        _ if npc.is_down() => 0,
                        Mode::Combat | Mode::Choked => 0,
                        Mode::Investigate | Mode::Search => 1,
                        Mode::Flee => 2,
                        _ => 3,
                    };
                    let faction = npc.faction.rsplit('.').next().unwrap_or("");
                    let actor = vm.as_ref().and_then(|v| v.actor_of_spawner(npc.spawner));
                    let speaker = Speaker { e, suspicious: npc.suspecting, group: &npc.story_group, tweaks, status, faction, relation: crate::npc::relation_to_corvo(npc, Some(&*level)), actor };
                    // (another character set it off: its own tweak's name, then those it comes from)
                    let other = r.with.and_then(|k| standing.get(k));
                    let own: Vec<String> = other.map(|o| npcs.get(o.e).ok().map(|(_, n, ..)| n.pawn.rsplit('.').next().unwrap_or("").to_string()).into_iter().chain(lineage(o.npc_type).iter().cloned()).collect()).unwrap_or_default();
                    let set_off = other.map(|o| SetOff {
                        group: &o.group,
                        tweaks: &own,
                        faction: o.faction.rsplit('.').next().unwrap_or(""),
                        possessed: possession.host == Some(o.e),
                        relation: match crate::npc::relation(Some(&level.scene), &npc.faction, &o.faction) {
                            1 => 0,
                            2 => 2,
                            _ => 1,
                        },
                    });
                    // its trees in turn, the next only where the walk gives way to it
                    let mut said = Said::Nothing;
                    for (k, &at) in r.hooks.iter().enumerate() {
                        let Some((v, b)) = hook_at(at) else { continue };
                        (voice, bark) = (v, b);
                        let from = if k == 0 { out_k } else { out_k.filter(|_| r.with.is_some()).or_else(|| hook_output(&b.class, npc)) };
                        // (what counts for whoever speaks its tree: kept under the first voice of it)
                        let key = *memory.shared.entry(at).or_insert_with(|| {
                            let all = level.scene.barks.iter().enumerate().filter(|(_, o)| o.tree == v.tree);
                            all.filter_map(|(i, o)| Some((i as u32, o.hooks.iter().position(|x| x.hook == b.hook && x.nodes.len() == b.nodes.len())?))).next().unwrap_or(at)
                        });
                        said = walk_bark(b, key, from.unwrap_or(0), &speaker, set_off.as_ref(), vm.as_deref(), &mut memory, &mut raised, now);
                        for c in raised.drain(..) {
                            let c = if let Came::Output(_, name) = c { Came::Output(v.tree.clone(), name) } else { c };
                            memory.came.push((npc.spawner, c));
                        }
                        if said != Said::Fallback {
                            break;
                        }
                    }
                    said
                };
                // a conversation of its tree, with the one who set it off: had if it can be now
                let can = match &said {
                    Said::Talk(conv) => vm.as_ref().is_some_and(|v| v.can_converse(npc.spawner, r.with.and_then(|k| standing.get(k)).map(|o| o.spawner), &voice.tree, conv)),
                    _ => false,
                };
                // (someone's coming near that leads to a conversation, not to be had yet: asked
                // again in a while. Our reading: the Lighthouse's guards stand in pairs and go
                // through their seven talks one at a time, 20 s apart, with Corvo within 17 m)
                if let (Some(o), Some(pi)) = (r.with.and_then(|k| standing.get(k)), PASSING.iter().take(2).position(|h| *h == bark.hook)) {
                    let talks = bark.nodes.iter().any(|n| matches!(n.step, dhcook::format::BarkStep::Conversation(_)));
                    if talks && !can && !matches!(said, Said::Line(_)) {
                        man.near.remove(&(e, o.e, pi as u8));
                        man.next.insert((e, bark.hook.clone()), now + 2.0);
                    }
                }
                if let Said::Talk(conv) = &said {
                    let other = r.with.and_then(|k| standing.get(k)).map(|o| o.spawner);
                    if log || trace {
                        info!("bark {} {}: a conversation with {other:?}, {}: {conv}", npc.name, bark.hook, if can { "had" } else { "not to be had" });
                    }
                    if can {
                        memory.came.push((npc.spawner, Came::Talk(voice.tree.clone(), conv.clone(), other)));
                        man.firing.retain(|f| f.who != e);
                        man.firing.push(Firing { who: e, group: r.group, quiet: r.quiet, corvo: r.corvo, flags: r.flags, until: now + 0.5, talk: Some(npc.spawner) });
                        let [lo, hi] = r.refire;
                        man.next.insert((e, bark.hook.clone()), now + lo + rand::random::<f32>() * (hi - lo).max(0.0));
                        fired.push((e, bark.hook.clone()));
                        if !ignore {
                            slots[quiet as usize] -= 1;
                            if slots[quiet as usize] < 1 {
                                break;
                            }
                        }
                    }
                    continue;
                }
                let line = if let Said::Line(i) = said { Some(i) } else { None };
                let Some((i, (event, text))) = line.and_then(|i| bark.lines.get(i).map(|l| (i, l))) else {
                    if log {
                        info!("bark {} {}: says nothing (output {out_k:?})", npc.name, bark.hook);
                    }
                    continue;
                };
                let len = event_length(event).unwrap_or(1.5);
                if log {
                    info!("bark {} {}: {event} \"{text}\" ({} {}, {d:.0} m)", npc.name, bark.hook, rules.groups.get(r.group as usize).map(|g| g.name.as_str()).unwrap_or("?"), if r.quiet { "quiet" } else { "loud" });
                }
                out.write(PostEvent::named(event, Some(t.translation + Vec3::Y * 0.7)).spoken_by(e));
                // sounds like *cough* are not subtitled; the rest as far as the line's voice
                // radius carries (the HUD's choice)
                if !text.is_empty() && !text.starts_with('*') {
                    let (radius, main) = bark.reach.get(i).copied().unwrap_or((30.0, true));
                    subs.write(Subtitle { text: text.clone(), secs: len, priority: false, by: Some(e), radius, main });
                }
                // (an interrupted line of its own gives way)
                man.firing.retain(|f| f.who != e);
                man.firing.push(Firing { who: e, group: r.group, quiet: r.quiet, corvo: r.corvo, flags: r.flags, until: now + len, talk: None });
                let [lo, hi] = r.refire;
                man.next.insert((e, bark.hook.clone()), now + lo + rand::random::<f32>() * (hi - lo).max(0.0));
                fired.push((e, bark.hook.clone()));
                // the call its line carries to the others of its side (the dialog hooks' flags,
                // 0x00C9BB50): a cry for help, a search request, a notice; no line, no call
                let kind = if HELP_HOOKS.contains(&bark.hook.as_str()) {
                    Some(crate::npc::CallKind::Help)
                } else if SEARCH_HOOKS.contains(&bark.hook.as_str()) {
                    Some(crate::npc::CallKind::Search)
                } else if bark.hook == "ATTENTION_NOTICE_BEGIN" {
                    Some(crate::npc::CallKind::Notice)
                } else {
                    None
                };
                if let Some(kind) = kind {
                    calls.write(crate::npc::AllyCall { from: t.translation, spot: npc.last_seen.or(npc.target).unwrap_or(t.translation), faction: npc.faction.clone(), kind });
                }
                if !ignore {
                    slots[quiet as usize] -= 1;
                    if slots[quiet as usize] < 1 {
                        break;
                    }
                }
            }
        }
    }
    // what went out: a taunt said, the time since it last spoke
    for (e, hook) in fired {
        if let Ok((_, _, _, Some(mut st), ..)) = npcs.get_mut(e) {
            st.since = 0.0;
            if hook.starts_with("UNREACH_") || hook == "COMBAT_CANT_REACH" {
                st.taunt = false;
            }
        }
    }
    // (speakers gone: their refires forgotten)
    if man.next.len() > 4096 {
        man.next.retain(|_, at| *at > now);
    }
    if man.near.len() > 8192 {
        man.near.retain(|(a, b, _), _| standing.iter().any(|s| s.e == *a) && standing.iter().any(|s| s.e == *b));
    }
}

/// What the barks came to besides their lines: the scripts told of their trees' outputs and
/// flags, and the conversations had.
fn bark_effects(mut memory: ResMut<BarkMemory>, vm: Option<ResMut<crate::kismet::Vm>>) {
    if memory.came.is_empty() {
        return;
    }
    let came = std::mem::take(&mut memory.came);
    let Some(mut vm) = vm else { return };
    for (spawner, c) in came {
        match c {
            Came::Output(tree, name) => vm.bark_output(spawner, &tree, &name),
            Came::Flag(f) => vm.bark_flag(f),
            Came::Talk(tree, conv, with) => vm.converse(spawner, with, &tree, &conv),
        }
    }
}

#[cfg(test)]
mod walk_tests {
    use super::*;
    use dhcook::format::{BarkHook, BarkNode, BarkStep, KBranch};

    fn hook(nodes: Vec<(BarkStep, Vec<i32>)>, roots: Vec<i32>) -> BarkHook {
        BarkHook {
            hook: "TEST".into(),
            lines: (0..4).map(|i| (format!("Play_{i}"), format!("line {i}"))).collect(),
            reach: Vec::new(),
            class: String::new(),
            by_output: Vec::new(),
            nodes: nodes.into_iter().map(|(step, outs)| BarkNode { step, outs }).collect(),
            roots,
            links: Vec::new(),
            near: None,
        }
    }

    /// The line a graph says (none: nothing said).
    #[allow(clippy::too_many_arguments)]
    fn walk(h: &BarkHook, key: (u32, usize), out: usize, (e, suspicious, group, tweaks): (Entity, bool, &str, &[String]), (status, faction, relation): (u8, &str, u8), vm: Option<&crate::kismet::Vm>, mem: &mut BarkMemory, now: f32) -> Option<usize> {
        let by = Speaker { e, suspicious, group, tweaks, status, faction, relation, actor: None };
        match walk_bark(h, key, out, &by, None, vm, mem, &mut Vec::new(), now) {
            Said::Line(i) => Some(i),
            _ => None,
        }
    }

    /// A graph's outputs are raised on the way, its conversation ends the walk, and a time limit
    /// counts only once something comes of it; who set it off is asked of another character.
    #[test]
    fn a_bark_raises_its_outputs_and_comes_to_a_conversation() {
        let e = Entity::from_raw_u32(1).unwrap();
        let mut mem = BarkMemory::default();
        let by = Speaker { e, suspicious: false, group: "", tweaks: &[], status: 3, faction: "", relation: 1, actor: None };
        // two guards passing: once a minute, not with one possessed
        let h = hook(
            vec![
                (BarkStep::Branch(KBranch::Possessed { initiator: true }), vec![1, 3]),
                (BarkStep::TimeLimit(60.0), vec![2, -1]),
                (BarkStep::Conversation("GuardsPassing".into()), vec![]),
                (BarkStep::TimeLimit(60.0), vec![-1, -1]),
            ],
            vec![0],
        );
        let guard = SetOff::default();
        let host = SetOff { possessed: true, ..Default::default() };
        let mut none = Vec::new();
        assert_eq!(walk_bark(&h, (0, 0), 0, &by, Some(&guard), None, &mut mem, &mut none, 0.0), Said::Talk("GuardsPassing".into()));
        assert_eq!(walk_bark(&h, (0, 0), 0, &by, Some(&guard), None, &mut mem, &mut none, 30.0), Said::Nothing);
        assert_eq!(walk_bark(&h, (0, 0), 0, &by, Some(&guard), None, &mut mem, &mut none, 61.0), Said::Talk("GuardsPassing".into()));
        assert_eq!(walk_bark(&h, (0, 0), 0, &by, Some(&host), None, &mut mem, &mut none, 200.0), Said::Nothing);
        assert!(!mem.passed.keys().any(|k| k.3 == 3), "nothing came of it");
        // a second shove: its output, then its line
        let h = hook(
            vec![
                (BarkStep::Branch(KBranch::Sequential { count: 2, looping: false, global: false }), vec![2, 1]),
                (BarkStep::Output("ThugsSecondPush".into()), vec![2]),
                (BarkStep::Line(0), vec![]),
            ],
            vec![0],
        );
        for (n, raises) in [(0, 0), (1, 1)] {
            let mut raised = Vec::new();
            assert_eq!(walk_bark(&h, (0, 1), 0, &by, None, None, &mut mem, &mut raised, n as f32), Said::Line(0));
            assert_eq!(raised.len(), raises, "push {n}");
        }
        // an output and nothing said
        let h = hook(vec![(BarkStep::Output("Found Corpse".into()), vec![])], vec![0]);
        let mut raised = Vec::new();
        assert_eq!(walk_bark(&h, (0, 2), 0, &by, None, None, &mut mem, &mut raised, 0.0), Said::Nothing);
        assert_eq!(raised.len(), 1);
        // the walk given up to the next tree
        let h = hook(vec![(BarkStep::Fallback, vec![])], vec![0]);
        assert_eq!(walk_bark(&h, (0, 3), 0, &by, None, None, &mut mem, &mut none, 0.0), Said::Fallback);
    }

    /// A distraction's word is the output of the distractor, else of its category; none, and
    /// the hook can't start.
    #[test]
    fn a_distraction_bark_answers_what_was_stopped_at() {
        let mut h = hook(vec![], vec![]);
        h.links = vec![(String::new(), "Fireplace".into()), (String::new(), "Art".into()), ("DisNPCDistractor_3".into(), String::new())];
        assert_eq!(distraction_output(&h, ("DisNPCDistractor_9", "Art")), Some(1));
        assert_eq!(distraction_output(&h, ("DisNPCDistractor_3", "Art")), Some(1));
        assert_eq!(distraction_output(&h, ("DisNPCDistractor_3", "")), Some(2));
        assert_eq!(distraction_output(&h, ("DisNPCDistractor_9", "")), None);
        assert_eq!(distraction_output(&h, ("DisNPCDistractor_9", "Piano")), None);
    }

    #[test]
    fn a_bark_walks_by_suspicion_group_and_weights_to_a_line_or_to_nothing() {
        let e = Entity::from_raw_u32(1).unwrap();
        let mut mem = BarkMemory::default();
        // suspicion: 0 -> line 0, 1 -> nothing said
        let h = hook(vec![(BarkStep::Suspicion, vec![1, -1]), (BarkStep::Line(0), vec![])], vec![0]);
        assert_eq!(walk(&h, (0, 0), 0, (e, false, "", &[]), (3, "", 1), None, &mut mem, 0.0), Some(0));
        assert_eq!(walk(&h, (0, 0), 0, (e, true, "", &[]), (3, "", 1), None, &mut mem, 0.0), None);
        // the speaker's story group, else its "everyone else" way; one who set it off is Corvo
        let groups = vec!["Twk_ID_CityGuard".to_string(), "Twk_ID_LowerGuard".to_string()];
        let h = hook(vec![(BarkStep::StoryGroup { initiator: false, groups: groups.clone() }, vec![1, 2, 3]), (BarkStep::Line(1), vec![]), (BarkStep::Line(2), vec![]), (BarkStep::Line(3), vec![])], vec![0]);
        assert_eq!(walk(&h, (0, 1), 0, (e, false, "Twk_ID_LowerGuard", &[]), (3, "", 1), None, &mut mem, 0.0), Some(2));
        assert_eq!(walk(&h, (0, 1), 0, (e, false, "Twk_ID_Thug", &[]), (3, "", 1), None, &mut mem, 0.0), Some(3));
        let h2 = hook(vec![(BarkStep::StoryGroup { initiator: true, groups }, vec![1, 2, 3]), (BarkStep::Line(1), vec![]), (BarkStep::Line(2), vec![]), (BarkStep::Line(3), vec![])], vec![0]);
        assert_eq!(walk(&h2, (0, 2), 0, (e, false, "Twk_ID_CityGuard", &[]), (3, "", 1), None, &mut mem, 0.0), Some(3));
        // how it stands to a fight: only calm, its "otherwise" way, says its line
        let h4 = hook(vec![(BarkStep::Branch(KBranch::CombatStatus), vec![-1, -1, -1, 1]), (BarkStep::Line(4), vec![])], vec![0]);
        assert_eq!(walk(&h4, (0, 6), 0, (e, false, "", &[]), (3, "", 1), None, &mut mem, 0.0), Some(4));
        assert_eq!(walk(&h4, (0, 6), 0, (e, false, "", &[]), (0, "", 1), None, &mut mem, 0.0), None);
        // the speaker's tweaks: the first entry it is or derives from, else the last way
        let tw = vec![("Twk_Pawn_Weeper".to_string(), false), ("Twk_Pawn_CityGuard".to_string(), false)];
        let h3 = hook(vec![(BarkStep::Branch(KBranch::Tweaks { initiator: false, tweaks: tw }), vec![1, 2, 3]), (BarkStep::Line(1), vec![]), (BarkStep::Line(2), vec![]), (BarkStep::Line(3), vec![])], vec![0]);
        assert_eq!(walk(&h3, (0, 5), 0, (e, false, "", &["Twk_Pawn_CityGuard_A".to_string(), "Twk_Pawn_CityGuard".to_string()]), (3, "", 1), None, &mut mem, 0.0), Some(2));
        assert_eq!(walk(&h3, (0, 5), 0, (e, false, "", &[]), (3, "", 1), None, &mut mem, 0.0), Some(3));
        // a random branch by its weights: all on the second way
        let h = hook(vec![(BarkStep::Branch(KBranch::Random { weights: vec![0.0, 100.0], unique: false }), vec![1, 2]), (BarkStep::Line(0), vec![]), (BarkStep::Line(1), vec![])], vec![0]);
        assert!((0..20).all(|_| walk(&h, (0, 3), 0, (e, false, "", &[]), (3, "", 1), None, &mut mem, 0.0) == Some(1)));
        // a time limit: once, then its other way until the time is up
        let h = hook(vec![(BarkStep::TimeLimit(10.0), vec![1, -1]), (BarkStep::Line(0), vec![])], vec![0]);
        assert_eq!(walk(&h, (0, 4), 0, (e, false, "", &[]), (3, "", 1), None, &mut mem, 1.0), Some(0));
        assert_eq!(walk(&h, (0, 4), 0, (e, false, "", &[]), (3, "", 1), None, &mut mem, 5.0), None);
        assert_eq!(walk(&h, (0, 4), 0, (e, false, "", &[]), (3, "", 1), None, &mut mem, 12.0), Some(0));
    }
}
