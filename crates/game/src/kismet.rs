//! Runtime for the original level scripts (UE3 Kismet), cooked into `scene.kismet`.
//!
//! The graph is executed as in the original: events (level loaded, touch, use, death,
//! pickups, remote events, ...) activate output links; actions run when one of their inputs
//! is activated and activate their outputs (latent ones like `SeqAct_Delay` later). Ops with
//! no meaning here (sound, streaming, AI tuning, ...) pass straight through to their first
//! output so the flow they sit in carries on.
//!
//! The VM itself doesn't touch the world: actions queue [`Effect`]s that a separate system
//! applies (spawning NPCs, doors, visibility, teleports, objectives, fades, map travel).
//! `DH_KISMET_TRACE=1` logs every activation.

use crate::gameplay::{HudMessages, PlayerStats};
use crate::interact::{Door, Interaction, Pickup, Usable};
use crate::level::{LevelInfo, LevelInstance, LevelLight, LevelSpawnSet};
use crate::npc::{Alert, FromSpawner, Mode, Npc, NpcSpawned, SpawnRequest};
use crate::player::Player;
use crate::GameState;
use bevy::prelude::*;
use bevy_rapier3d::prelude::Collider;
use dhcook::format::{KVal, Kismet as Graph};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

pub struct KismetPlugin;

impl Plugin for KismetPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(GameState::InGame), setup.after(LevelSpawnSet).after(crate::npc::spawn_npcs))
            .add_systems(
                Update,
                (world_events, more_events, (destroyed_events, fired_events, script_shakes, recipe_events), run, (drop_start_effects, apply_effects).chain(), (update_ui, moved_usables), talk_prompts, speakers_look, conversing)
                    .chain()
                    .after(crate::interact::use_focus)
                    .run_if(in_state(GameState::InGame).and_then(resource_exists::<Vm>)),
            );
    }
}

/// A save (or a kept map's state) about to be put back: what the level's start-up scripts destroy,
/// hide and move meanwhile is not done to the world. The save lists only what differs from the
/// level as built, so a start-up that picks at random (which of Coldridge's four cells is the
/// prisoner's) would leave its own pick's changes beside the save's.
fn drop_start_effects(mut vm: ResMut<Vm>, pending: Option<Res<crate::save::PendingLoad>>) {
    if pending.is_some() && !vm.restored {
        vm.effects.retain(|e| !matches!(e, Effect::Destroy(_) | Effect::Hide(..) | Effect::Teleport(..)));
    }
}

/// The scripts' usables they moved (`SeqAct_Teleport`): their prompt goes with them (the
/// trigger by Brigmore's gallery painting, moved there from the studio as the lantern is taken;
/// before, it stayed in the studio and the painting could not be lit).
fn moved_usables(vm: Res<Vm>, mut usables: Query<(&Usable, &mut Transform), Without<crate::interact::UsableBounds>>) {
    if vm.moved.is_empty() && vm.touch_follow.is_empty() {
        return;
    }
    for (u, mut t) in &mut usables {
        // (or hung on a character, `SeqAct_AttachToActor`: Emily's, to be caught by)
        let carried = vm.touch_follow.get(&u.actor).and_then(|(s, from)| Some(Vec3::from(vm.g.actors.get(u.actor as usize)?.position) + *vm.npc_pos.get(s)? - (*from)?));
        if let Some(p) = carried.or_else(|| vm.moved.get(&u.actor).copied()) {
            let want = p + Vec3::Y * 0.2;
            if t.translation != want {
                t.translation = want;
            }
        }
    }
}

/// `SF_Global` flag the campaign sets when a real game starts (maps give their debug
/// loadout without it).
pub const REAL_GAME_STARTED: &str = "366014ed4b88bdb681e5d7a6cdb7791a";

/// A runtime value of a sequence variable.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Val {
    None,
    Bool(bool),
    Int(i32),
    Float(f32),
    Str(String),
    /// index into `kismet.actors`
    Actor(u32),
    /// a sequence op (events can be toggled through variables)
    Op(u32),
    Player,
    List(Vec<Val>),
    /// a vector (`SeqVar_Vector`), in the original's units and axes
    Vec3([f32; 3]),
}

impl Val {
    fn from_k(v: &KVal) -> Val {
        match v {
            KVal::Bool(b) => Val::Bool(*b),
            KVal::Int(i) => Val::Int(*i),
            KVal::Float(f) => Val::Float(*f),
            KVal::Str(s) => Val::Str(s.clone()),
            KVal::Vec3(v) => Val::Vec3(*v),
            KVal::Actor(a) => Val::Actor(*a),
            KVal::Op(o) => Val::Op(*o),
            KVal::Var(_) => Val::None,
            KVal::List(l) => Val::List(l.iter().map(Val::from_k).collect()),
        }
    }
    fn as_f32(&self) -> Option<f32> {
        match self {
            Val::Float(f) => Some(*f),
            Val::Int(i) => Some(*i as f32),
            Val::Bool(b) => Some(*b as i32 as f32),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            Val::Bool(b) => Some(*b),
            Val::Int(i) => Some(*i != 0),
            Val::Float(f) => Some(*f != 0.0),
            _ => None,
        }
    }
    /// Flatten object lists.
    fn items(self) -> Vec<Val> {
        match self {
            Val::List(l) => l.into_iter().flat_map(|v| v.items()).collect(),
            Val::None => Vec::new(),
            v => vec![v],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum DoorCmd {
    Open(bool),
    Close,
    Lock,
    Unlock,
}

/// The scripts' switches as the world reads them (kept from the VM's).
#[derive(Resource, Default)]
pub struct ScriptSwitches(pub Switches);

/// The scripts' switches over Corvo's means (saved with the game).
#[derive(Clone, Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Switches {
    /// Blood Thirst's adrenaline off (`DisSeqAct_AdrenalineToggle`: the Prison's opening)
    pub adrenaline_off: bool,
    /// the journal shut (`DisSeqAct_ToggleJournal`: the Tower's opening)
    pub journal_off: bool,
    /// no choking from behind (`DisSeqAct_ToggleChoke`)
    pub choke_off: bool,
    /// the game's own tutorials held back (`DisSeqAct_EnableSystemicTutorials`: the dream)
    pub systemic_off: bool,
    /// achievements not judged (`DisSeqAct_ToggleAchievementEval`)
    pub achievements_off: bool,
    /// the tutorial trackers the scripts switched off (`DisSeqAct_ToggleTutorial`'s
    /// `m_AffectedTutorials`, by `ETutorialTracker`: `crate::tutorials::TRACKERS`)
    #[serde(default)]
    pub trackers_off: u8,
}

/// A choice put to the player by a conversation (its speaker's actor in the low bits) rather
/// than by a script op.
pub const CONV_CHOICE: u32 = 0x8000_0000;

/// How long a knock's screen effect lasts unless stopped (s). (The manager's `m_KnockOutTimer`
/// runs it down natively; its start value isn't decoded: our reading, a stagger's few seconds.)
pub const KNOCK_TIME: f32 = 4.0;

/// Who walked into a trigger volume: Corvo (or Corvo inside a creature, UE3's possession
/// proxy pawn), or a character.
#[derive(Clone, Copy, Debug)]
enum Toucher {
    Player { proxy: bool },
    /// a character: its spawner, and whether it is down (a body)
    Npc { spawner: u32, down: bool },
}

/// The player's view held by a conversation on one of its speakers or on a thing
/// (`DisConv_PlayerLookAtSpeaker`, `DisConv_PlayerLookAtActor`): turned to it over `blend`
/// seconds, then kept within `limits` (yaw, pitch: radians) of it if constrained, zoomed till it
/// fills `zoom` of the screen; let go by `DisConv_PlayerStopLookAt`, its time (`left`) or the
/// conversation's end.
#[derive(Clone, Debug, Default)]
pub struct ConvLook {
    /// the conversation's dialogue actor
    pub owner: u32,
    /// the speaking actor looked at, else a place
    pub speaker: Option<u32>,
    pub point: Option<Vec3>,
    /// where it is now (the speaker's head)
    pub at: Option<Vec3>,
    pub blend: f32,
    /// seconds since it began
    pub t: f32,
    pub limits: Option<(f32, f32)>,
    pub zoom: Option<f32>,
    pub left: Option<f32>,
}

/// World changes requested by the scripts.
#[derive(Clone, Debug)]
pub enum Effect {
    /// the whole HUD shown (`Some(true)`), hidden, or toggled (`SeqAct_ToggleHUD`)
    HudAll(Option<bool>),
    /// a spawner's character asked for (by the op, told how it came out), and whether only out
    /// of Corvo's sight (`m_bSpawnEvenIfVisible` false)
    Spawn { spawner: u32, op: u32, unseen: bool },
    /// a movie played over everything (or stopped: None): the Tower's title card, the credits
    Movie(Option<String>),
    /// the scripts' post-processing on (its op) or off, over seconds
    /// (`DisSeqAct_UberPostProcess`)
    Post(Option<(u32, f32)>, f32),
    /// hide (true) / show (false) / toggle (None)
    Hide(Val, Option<bool>),
    Destroy(Val),
    Light(Val, Option<bool>),
    /// put somewhere, facing so (`None`: as it faces)
    Teleport(Val, Vec3, Option<f32>),
    /// its velocity set (m/s: `SeqAct_SetVelocity`)
    Velocity(Val, Vec3),
    /// put somewhere, keeping its facing unless a yaw is given (`SeqAct_SetLocation`)
    Place(Val, Option<Vec3>, Option<f32>),
    /// a map started outright (`SeqAct_ConsoleCommand` "start" / "open": the maps' own way on
    /// when played without the campaign)
    StartMap(String),
    Door(Val, DoorCmd),
    /// harm done (healed, if negative); put to sleep instead (`DisDamageType_InstantSleep`)
    Damage(Val, f32, bool, Option<f32>),
    Message(String),
    /// a tutorial line, up so long while shown (`m_fDuration`; unset: until put away), and
    /// whether it shows while the HUD is hidden (`m_bForceDisplay`)
    Tutorial(String, f32, bool),
    /// a tutorial line put away (`DisSeqAct_SetTutorialMessage`'s "Hide")
    HideTutorial(String),
    /// an objective added, updated, completed or failed (the objectives popup)
    Objective(crate::objnotify::ObjectiveNotice),
    /// a target's card on the HUD (`DisSeqAct_ShowTargetNotification`)
    TargetCard(crate::targetcard::Fate),
    /// a choice for the player (`DisSeqAct_DialogScriptedChoice`): the op, its options, its title
    Choice(u32, Vec<(usize, String)>, String),
    /// a place's name put up, and whether without its sound
    Location(String, bool),
    /// fade the screen to this opacity of a colour (sRGB), kept so once there or gone
    Fade { to: f32, time: f32, color: [f32; 3], keep: bool },

    Travel(String),
    /// the dead taken away (`DisSeqAct_CleanupBodies`)
    CleanupBodies,
    /// a character's kind changed (`DisSeqAct_DLC05_SetStoryGroup`)
    StoryGroup(Val, String),
    /// a player attribute's modifier set or gone (`DisSeqAct_AddAttributeModifier`): the
    /// attribute, its value
    AttrMod(String, Option<f32>),
    /// Dark Vision on for so long, or off (`DisSeqAct_DLC05_DarkVision`)
    DarkVision(Option<f32>),
    /// subtitle line and how long it shows
    Subtitle(String, f32),
    /// a streamed sublevel came in (true) or went out
    Stream(String, bool),
    /// a conversation's line: text, seconds, the speaking actor, its voice radius (m) and
    /// whether a main subtitle
    Line(String, f32, Option<u32>, (f32, bool)),
    /// back from black (a skipped matinee's director fade)
    FadeIn(f32),
    /// post a Wwise event (at an actor)
    Sound(String, Option<Val>),
    /// a conversation's voice (at the speaking actor)
    Voice(String, Option<Val>),
    /// start / stop a placed ambient sound actor
    Ambient(Val, bool),
    /// give (level > 0) or take (0) one of Corvo's powers
    Power(String, u8),
    /// open a store (its tweak object's name; the op that opened it, for its outputs)
    Store(String, u32),
    /// save the game (`DisSeqAct_AutoSave`, at mission starts and milestones; a mission
    /// start's: its number)
    AutoSave(Option<u8>),
    /// a key onto Corvo's ring (`DisSeqAct_AddKey`: its `m_Name`)
    Key(String),
    /// an abstract item (note, invitation) taken from Corvo: its object path
    TakeItem(String),
    /// a part of the HUD shown (true) or hidden
    Hud(String, bool),
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct OpState {
    disabled: bool,
    fired: u32,
    init: bool,
    gate_open: bool,
    index: i32,
    and_seen: u64,
    paused: bool,
    /// a switch's outputs turned off once fired (`bAutoDisableLinks`)
    #[serde(default)]
    off: u64,
    /// when an event last fired (`ReTriggerDelay`)
    #[serde(default)]
    last: Option<f32>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Latent {
    Delay { op: u32, left: f32 },
    /// a playing matinee: position, length, direction x play rate, cooked matinee and the
    /// actors bound to each of its groups
    Interp {
        op: u32,
        t: f32,
        len: f32,
        rate: f32,
        looping: bool,
        paused: bool,
        matinee: Option<u32>,
        binds: Vec<(u32, Vec<u32>)>,
        /// its sections' pins pulled (SCT_<pin> inputs): those sections no longer hold it,
        /// and how often each section has looped by itself
        #[serde(default)]
        released: Vec<String>,
        #[serde(default)]
        loops: Vec<u32>,
    },
    /// characters asked for: those not yet come nor refused, whether any came or was refused
    /// since the op's outputs last told of it (asked again on a load: the requests aren't kept)
    Spawn {
        op: u32,
        left: f32,
        #[serde(default)]
        waiting: Option<Vec<u32>>,
        #[serde(default)]
        came: [bool; 2],
        #[serde(skip)]
        asked: bool,
    },
    After { op: u32, out: usize, left: f32 },
    /// a conversation started on a dialogue actor (input name)
    Dialog { actor: u32, input: String, left: f32 },
    /// a door the scripts move, telling its scripts when it has swung (opened?)
    DoorSwung { actor: u32, opened: bool, left: f32 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum TaskState {
    Inactive,
    Active,
    Completed,
    Failed,
}

/// A task state by its `EDisTaskState` name.
fn task_state(name: Option<&str>) -> Option<TaskState> {
    match name? {
        "DTS_Inactive" => Some(TaskState::Inactive),
        "DTS_Active" => Some(TaskState::Active),
        "DTS_Completed" => Some(TaskState::Completed),
        "DTS_Failed" => Some(TaskState::Failed),
        _ => None,
    }
}

#[cfg(test)]
mod flow_tests {
    use super::*;
    use dhcook::format::{KInput, KOp, KOutput};

    fn switch(class: &str, links: usize, props: &[(&str, KVal)]) -> Vm {
        let mut g = Graph::default();
        g.ops.push(KOp {
            class: class.into(),
            name: format!("{class}_0"),
            inputs: vec![KInput { desc: "In".into(), ..Default::default() }, KInput { desc: "Reset".into(), ..Default::default() }],
            outputs: (0..links).map(|i| KOutput { desc: format!("Link {}", i + 1), links: vec![(1 + i as u32, 0, 0.0)], linked: None }).collect(),
            props: props.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
            ..Default::default()
        });
        for i in 0..links {
            g.ops.push(KOp { class: "SeqAct_Log".into(), name: format!("SeqAct_Log_{i}"), ..Default::default() });
        }
        Vm::new(Arc::new(g), &[])
    }

    #[test]
    fn a_random_switch_with_auto_disable_never_repeats_until_reset() {
        let mut vm = switch("SeqAct_RandomSwitch", 3, &[("LinkCount", KVal::Int(3)), ("bAutoDisableLinks", KVal::Bool(true))]);
        let mut picked = Vec::new();
        for _ in 0..3 {
            vm.queue.clear();
            vm.exec(0, 0);
            picked.extend(vm.queue.iter().map(|q| q.0));
        }
        picked.sort();
        assert_eq!(picked, vec![1, 2, 3]);
        // all off: nothing more until Reset
        vm.queue.clear();
        vm.exec(0, 0);
        assert!(vm.queue.is_empty());
        vm.exec(0, 1);
        vm.exec(0, 0);
        assert_eq!(vm.queue.len(), 1);
    }

    /// What an op leads to is done before its neighbour's turn, and a gate told to close with
    /// something coming in closes first (Lord Shaw's duel, counted down once).
    #[test]
    fn what_an_op_leads_to_comes_before_its_neighbour() {
        let op = |class: &str, outs: Vec<(u32, u32, f32)>| KOp {
            class: class.into(),
            inputs: ["In", "Open", "Close", "Toggle"].map(|d| KInput { desc: d.into(), ..Default::default() }).into(),
            outputs: vec![KOutput { desc: "Out".into(), links: outs, linked: None }],
            ..Default::default()
        };
        let counted = |links: Vec<(u32, u32, f32)>| {
            let mut g = Graph::default();
            // 0 leads to 1 and 2 as told, 1 (a gate) to 3 (a count), 2 closes the gate
            g.ops.push(op("SeqAct_Log", links));
            g.ops.push(op("SeqAct_Gate", vec![(3, 0, 0.0)]));
            g.ops.push(op("SeqAct_Log", vec![(1, 2, 0.0), (1, 0, 0.0)]));
            g.ops.push(KOp { class: "SeqAct_ToggleCinematicMode".into(), ..Default::default() });
            let mut vm = Vm::new(Arc::new(g), &[]);
            vm.activate(0, 0, false);
            vm.pump();
            vm.ai_fx.len()
        };
        // through the gate, then closed: once
        assert_eq!(counted(vec![(1, 0, 0.0), (2, 0, 0.0)]), 1);
        // closed first: not at all
        assert_eq!(counted(vec![(2, 0, 0.0), (1, 0, 0.0)]), 0);
    }

    /// The scripts sending characters somewhere hear of the last there, and of each kept from it.
    #[test]
    fn a_go_to_is_done_once_the_last_is_there() {
        let mut vm = switch("DisSeqAct_AIGoToActor", 4, &[]);
        let told = |vm: &mut Vm| std::mem::take(&mut vm.queue).into_iter().map(|q| q.0 - 1).collect::<Vec<_>>();
        vm.go_tos.insert(0, vec![7, 8, 9]);
        vm.went(0, 7, 1);
        assert!(told(&mut vm).is_empty());
        // (one not of it)
        vm.went(0, 5, 1);
        vm.went(0, 8, 3);
        assert_eq!(told(&mut vm), vec![3]);
        vm.went(0, 9, 1);
        assert_eq!(told(&mut vm), vec![1]);
        vm.went(0, 9, 1);
        assert!(told(&mut vm).is_empty() && vm.go_tos.is_empty());
    }

    #[test]
    fn a_scene_loops_its_section_till_its_pin_is_pulled() {
        use dhcook::format::{KInterpGroup, KLink, KMatinee, KTrack, KVar};
        let mut g = Graph::default();
        let inputs = ["Play", "Reverse", "Stop", "Pause", "Change Dir", "SCT_Loop"];
        let outputs = ["Completed", "Reversed", "Interrupted", "Stopped", "Started"];
        g.ops.push(KOp {
            class: "SeqAct_Interp".into(),
            inputs: inputs.iter().map(|d| KInput { desc: d.to_string(), ..Default::default() }).collect(),
            outputs: outputs.iter().map(|d| KOutput { desc: d.to_string(), links: if *d == "Completed" { vec![(1, 0, 0.0)] } else { vec![] }, linked: None }).collect(),
            vars: vec![KLink { desc: "Data".into(), vars: vec![0], write: false }],
            ..Default::default()
        });
        g.ops.push(KOp { class: "SeqAct_Log".into(), ..Default::default() });
        g.vars.push(KVar { class: "InterpData".into(), props: [("InterpLength".to_string(), KVal::Float(3.0)), ("Matinee".to_string(), KVal::Int(0))].into_iter().collect(), ..Default::default() });
        let tracks = vec![KTrack::Pins(vec![(0.5, 1.0, "Loop".into())]), KTrack::PinModes(vec![(false, false, 0)])];
        g.matinees.push(KMatinee { length: 3.0, groups: vec![KInterpGroup { name: "AI".into(), tracks, ..Default::default() }], ..Default::default() });
        let mut vm = Vm::new(Arc::new(g), &[]);
        vm.exec(0, 0);
        vm.queue.clear();
        for _ in 0..100 {
            vm.tick(0.1);
        }
        assert!(!vm.queue.iter().any(|q| q.0 == 1), "held in its loop");
        vm.exec(0, 5);
        for _ in 0..40 {
            vm.tick(0.1);
        }
        assert!(vm.queue.iter().any(|q| q.0 == 1), "let go, it plays out");
    }

    /// A scene goes on while its characters only notice something, and breaks off as one fights,
    /// is struck (unless it minds no blow) or falls; one of low priority at less, one whose brain
    /// holds scenes above its fighting at nothing but being taken; one down, it never begins.
    #[test]
    fn a_scene_breaks_off_for_what_its_priority_gives_way_to() {
        use dhcook::format::{KActor, KInterpGroup, KLink, KMatinee, KVar};
        let make = |low: bool, unhurt: bool, keeps: bool| {
            let mut g = Graph::default();
            let outputs = ["Completed", "Reversed", "Interrupted", "Stopped", "Started"];
            let mut props = std::collections::BTreeMap::new();
            if low {
                props.insert("m_AIBehaviorPriority".to_string(), KVal::Str("ESAP_LowPriority".into()));
            }
            g.ops.push(KOp {
                class: "SeqAct_Interp".into(),
                inputs: vec![KInput { desc: "Play".into(), ..Default::default() }],
                outputs: outputs.iter().enumerate().map(|(i, d)| KOutput { desc: d.to_string(), links: vec![(1 + i as u32, 0, 0.0)], linked: None }).collect(),
                vars: vec![KLink { desc: "Data".into(), vars: vec![0], write: false }, KLink { desc: "Guard".into(), vars: vec![1], write: false }],
                props,
                ..Default::default()
            });
            for _ in 0..5 {
                g.ops.push(KOp { class: "SeqAct_Log".into(), ..Default::default() });
            }
            g.vars.push(KVar { class: "InterpData".into(), props: [("InterpLength".to_string(), KVal::Float(30.0)), ("Matinee".to_string(), KVal::Int(0))].into_iter().collect(), ..Default::default() });
            g.vars.push(KVar { class: "SeqVar_Object".into(), props: [("ObjValue".to_string(), KVal::Actor(0))].into_iter().collect(), ..Default::default() });
            g.actors.push(KActor { spawner: Some(0), ..Default::default() });
            g.matinees.push(KMatinee { length: 30.0, groups: vec![KInterpGroup { name: "Guard".into(), ai: true, unhurt, keeps, ..Default::default() }], ..Default::default() });
            Vm::new(Arc::new(g), &[])
        };
        let broken = |low: bool, unhurt: bool, keeps: bool, call: Call| {
            let mut vm = make(low, unhurt, keeps);
            vm.exec(0, 0);
            vm.tick(0.1);
            vm.queue.clear();
            vm.calls.insert(0, call);
            vm.tick(0.1);
            vm.queue.iter().any(|q| q.0 == 3)
        };
        let at = |slot: u8| Call { slot, ..Default::default() };
        let (reels, taken) = (Call { reels: true, ..Default::default() }, Call { taken: true, comply: true, ..Default::default() });
        assert!(!broken(false, false, false, at(3)) && broken(false, false, false, at(5)));
        assert!(broken(true, false, false, at(3)) && !broken(true, false, false, at(0)));
        assert!(!broken(false, false, false, Call { comply: true, ..at(11) }));
        assert!(broken(false, false, false, reels) && !broken(false, true, false, reels));
        assert!(broken(false, true, false, taken) && !broken(false, true, true, taken));
        let mut vm = make(false, false, false);
        vm.calls.insert(0, taken);
        vm.exec(0, 0);
        assert_eq!(vm.queue.drain(..).map(|q| q.0).collect::<Vec<_>>(), [3]);
    }

    /// Talked to, a character's one-shot words answer first; where they give way
    /// (`DisConv_TryFallbackTree`) its own tree answers, and where they end otherwise it says
    /// nothing.
    #[test]
    fn a_one_shot_gives_way_to_the_speakers_own_tree_only_by_its_fallback_node() {
        use dhcook::format::{KConversation, KDialogNode, KDialogNodeKind as K, KDialogTree};
        let hook = || KDialogNode { kind: K::Hook { hook: "DDH_PLAYER_USED".into(), inputs: Vec::new(), poll: None }, outs: vec![1] };
        let conv = |p: &str, once: bool| KConversation { label: p.into(), path: p.into(), once, ..Default::default() };
        for (end, answers) in [(K::Fallback, true), (K::Conversation(0), false)] {
            let mut g = Graph::default();
            g.dialog_trees.push(KDialogTree { path: "OneShot".into(), conversations: vec![conv("Moment", true)], nodes: vec![hook(), KDialogNode { kind: end, outs: vec![] }] });
            g.dialog_trees.push(KDialogTree { path: "Own".into(), conversations: vec![conv("Chatter", false)], nodes: vec![hook(), KDialogNode { kind: K::Conversation(0), outs: vec![] }] });
            let mut vm = Vm::new(Arc::new(g), &[]);
            vm.speaker_tree.insert(6, 0);
            vm.speaker_tree.insert(5, 1);
            vm.pawn_oneshot.insert(5, 6);
            // (the moment's words already said)
            vm.fired_convs.insert("Moment".into());
            assert_eq!(vm.talk(5), answers);
            assert_eq!(vm.convs.iter().any(|c| c.0 == 5 && c.1 == 1), answers);
        }
    }

    /// A named variable inside a subsequence finds the sequence's own external link of that name
    /// (each Coldridge cell locker's `Solution01`), standing for what its caller links there.
    #[test]
    fn a_named_variable_finds_its_sequences_external_link() {
        use dhcook::format::{KLink, KVar};
        let mut g = Graph::default();
        let int = |v: i32, parent: Option<u32>| KVar { class: "SeqVar_Int".into(), parent, props: [("IntValue".to_string(), KVal::Int(v))].into_iter().collect(), ..Default::default() };
        g.vars.push(int(5, None));
        g.vars.push(KVar { class: "SeqVar_External".into(), name: "Solution".into(), parent: Some(0), props: [("VariableLabel".to_string(), KVal::Str("Solution".into()))].into_iter().collect() });
        g.vars.push(KVar { class: "SeqVar_Named".into(), parent: Some(0), props: [("FindVarName".to_string(), KVal::Str("Solution".into()))].into_iter().collect(), ..Default::default() });
        g.vars.push(int(5, Some(0)));
        g.ops.push(KOp { class: "Sequence".into(), vars: vec![KLink { desc: "Solution".into(), vars: vec![0], write: false }], ..Default::default() });
        g.ops.push(KOp {
            class: "SeqCond_CompareInt".into(),
            parent: Some(0),
            inputs: vec![KInput { desc: "In".into(), ..Default::default() }],
            outputs: vec![KOutput { desc: "A == B".into(), links: vec![(2, 0, 0.0)], linked: None }, KOutput { desc: "A != B".into(), links: vec![], linked: None }],
            vars: vec![KLink { desc: "A".into(), vars: vec![2], write: false }, KLink { desc: "B".into(), vars: vec![3], write: false }],
            ..Default::default()
        });
        g.ops.push(KOp { class: "SeqAct_Log".into(), parent: Some(0), ..Default::default() });
        let mut vm = Vm::new(Arc::new(g), &[]);
        vm.exec(1, 0);
        assert!(vm.queue.iter().any(|q| q.0 == 2), "matched its caller's solution");
    }

    /// Tasks start as their objective has them start, the task actions touch only tasks of an
    /// objective given (unless told otherwise), a state left unset is the class's inactive one,
    /// and an objective is done with its last task.
    #[test]
    fn tasks_start_as_set_and_complete_their_objective() {
        use dhcook::format::{KLink, KObjective, KTask, KVar};
        let mut g = Graph::default();
        g.objectives.push(KObjective {
            path: "Obj".into(),
            text: "Objective".into(),
            tasks: vec![
                KTask { path: "Obj.A".into(), text: "A".into(), initial: Some("DTS_Inactive".into()), ..Default::default() },
                KTask { path: "Obj.B".into(), text: "B".into(), ..Default::default() },
            ],
            ..Default::default()
        });
        let var = |class: &str, k: &str, v: &str| KVar { class: class.into(), props: [(k.to_string(), KVal::Str(v.into()))].into_iter().collect(), ..Default::default() };
        g.vars.push(var("SeqVar_Object", "ObjValue", "Obj"));
        g.vars.push(var("DisSeqVar_Task", "m_pDummyTask", "Obj.A"));
        g.vars.push(var("DisSeqVar_Task", "m_pDummyTask", "Obj.B"));
        let op = |class: &str, var: u32, props: &[(&str, KVal)]| KOp {
            class: class.into(),
            inputs: vec![KInput { desc: "In".into(), ..Default::default() }],
            outputs: vec![KOutput { desc: "Out".into(), links: vec![], linked: None }],
            vars: vec![KLink { desc: if class.contains("Objective") { "Objective".into() } else { "Task".into() }, vars: vec![var], write: false }],
            props: props.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
            ..Default::default()
        };
        let state = |s: &str| ("m_TaskState", KVal::Str(s.into()));
        g.ops.push(op("DisSeqAct_SetTaskState", 1, &[state("DTS_Completed")]));
        g.ops.push(op("DisSeqAct_AddObjective", 0, &[]));
        g.ops.push(op("DisSeqAct_SetTaskState", 1, &[state("DTS_Active")]));
        g.ops.push(op("DisSeqAct_SetTaskState", 2, &[]));
        g.ops.push(op("DisSeqAct_SetTaskState", 1, &[state("DTS_Completed")]));
        g.ops.push(op("DisSeqAct_SetTaskState", 2, &[state("DTS_Completed")]));
        let mut vm = Vm::new(Arc::new(g), &[]);
        let st = |vm: &Vm, p: &str| vm.tasks.get(p).map(|t| t.0);
        // (before its objective is given: nothing)
        vm.exec(0, 0);
        assert_eq!(st(&vm, "Obj.A"), None);
        vm.exec(1, 0);
        assert_eq!((st(&vm, "Obj.A"), st(&vm, "Obj.B")), (Some(TaskState::Inactive), Some(TaskState::Active)));
        vm.exec(2, 0);
        vm.exec(3, 0);
        assert_eq!((st(&vm, "Obj.A"), st(&vm, "Obj.B")), (Some(TaskState::Active), Some(TaskState::Inactive)));
        vm.exec(4, 0);
        assert_eq!(st(&vm, "Obj"), Some(TaskState::Active), "one task left");
        vm.exec(5, 0);
        assert_eq!(st(&vm, "Obj"), Some(TaskState::Completed));
    }

    /// A one-shot dialogue set on the op alone speaks as one linked to it does, and so does one
    /// whose link goes by the property's name (Lord Shaw's duel, Captain Curnow's warning).
    #[test]
    fn a_one_shot_set_on_the_op_itself_is_the_one_spoken() {
        use dhcook::format::{KActor, KLink, KVar};
        let mut g = Graph::default();
        g.actors = vec![KActor::default(), KActor::default(), KActor::default()];
        let var = |a: u32| KVar { class: "SeqVar_Object".into(), props: [("ObjValue".to_string(), KVal::Actor(a))].into_iter().collect(), ..Default::default() };
        g.vars = vec![var(1), var(2)];
        let op = |own: Option<u32>, link: Option<(&str, u32)>| KOp {
            class: "DisSeqAct_DialogInputs".into(),
            props: own.map(|a| ("m_pDialogOneShot".to_string(), KVal::Actor(a))).into_iter().collect(),
            vars: link.map(|(d, v)| KLink { desc: d.into(), vars: vec![v], write: false }).into_iter().collect(),
            ..Default::default()
        };
        g.ops = vec![op(Some(0), None), op(None, Some(("m_pDialogOneShot", 0))), op(Some(0), Some(("DialogOneShot", 1)))];
        let vm = Vm::new(Arc::new(g), &[]);
        let who = |op: u32| vm.read_or_own(op, "DialogOneShot", "m_pDialogOneShot");
        assert_eq!((who(0), who(1), who(2)), (vec![Val::Actor(0)], vec![Val::Actor(1)], vec![Val::Actor(2)]));
    }

    /// Whether someone is alive: hurt or out cold he is, dead or gone he isn't.
    #[test]
    fn the_dead_and_the_gone_are_not_alive() {
        use dhcook::format::{KActor, KLink, KVar};
        let mut g = Graph::default();
        g.actors.push(KActor { spawner: Some(3), ..Default::default() });
        g.vars.push(KVar { class: "SeqVar_Object".into(), props: [("ObjValue".to_string(), KVal::Actor(0))].into_iter().collect(), ..Default::default() });
        let out = |d: &str, to: u32| KOutput { desc: d.into(), links: vec![(to, 0, 0.0)], ..Default::default() };
        g.ops.push(KOp { class: "SeqCond_IsAlive".into(), vars: vec![KLink { desc: "Players".into(), vars: vec![0], write: false }], outputs: vec![out("True", 1), out("False", 2)], ..Default::default() });
        for _ in 0..2 {
            g.ops.push(KOp { class: "DisSeqAct_SetStoryFlag".into(), props: [("m_StoryFlag".to_string(), KVal::Str("x".into()))].into_iter().collect(), ..Default::default() });
        }
        g.ops[2].props.insert("m_StoryFlag".into(), KVal::Str("dead".into()));
        let alive = |h: Option<f32>| {
            let mut vm = Vm::new(Arc::new(g.clone()), &[]);
            h.map(|h| vm.npc_health.insert(3, h));
            vm.exec(0, 0);
            vm.pump();
            (vm.flag("x"), vm.flag("dead"))
        };
        assert_eq!((alive(Some(1.0)), alive(Some(0.0)), alive(None)), ((true, false), (false, true), (false, true)));
    }

    /// A usable object toggled off can't be used till toggled on again.
    #[test]
    fn usables_toggle_off_and_on() {
        use dhcook::format::{KActor, KLink, KVar};
        let mut g = Graph::default();
        g.actors.push(KActor { class: "DishonoredUsableObject".into(), ..Default::default() });
        g.vars.push(KVar { class: "SeqVar_Object".into(), props: [("ObjValue".to_string(), KVal::Actor(0))].into_iter().collect(), ..Default::default() });
        g.ops.push(KOp {
            class: "SeqAct_Toggle".into(),
            inputs: ["Turn On", "Turn Off", "Toggle"].iter().map(|d| KInput { desc: (*d).into(), ..Default::default() }).collect(),
            vars: vec![KLink { desc: "Target".into(), vars: vec![0], write: false }],
            ..Default::default()
        });
        let mut vm = Vm::new(Arc::new(g), &[]);
        vm.exec(0, 1);
        assert!(vm.usable_off(0));
        vm.exec(0, 2);
        assert!(!vm.usable_off(0));
        vm.exec(0, 1);
        vm.exec(0, 0);
        assert!(!vm.usable_off(0));
    }

    /// A task's marker goes with the character it was on once the scripts destroy them, the
    /// task's others staying.
    #[test]
    fn a_marker_goes_with_what_the_scripts_destroy() {
        use dhcook::format::{KActor, KLink, KVar};
        let mut g = Graph::default();
        for s in 0..2 {
            g.actors.push(KActor { spawner: Some(s), ..Default::default() });
        }
        g.vars.push(KVar { class: "SeqVar_Object".into(), props: [("ObjValue".to_string(), KVal::Actor(0))].into_iter().collect(), ..Default::default() });
        g.ops.push(KOp {
            class: "SeqAct_Destroy".into(),
            inputs: vec![KInput { desc: "In".into(), ..Default::default() }],
            vars: vec![KLink { desc: "Target".into(), vars: vec![0], write: false }],
            ..Default::default()
        });
        let mut vm = Vm::new(Arc::new(g), &[]);
        vm.task_targets.insert("Free".into(), (0, "Captive".into()));
        vm.task_targets.insert("Free#1".into(), (1, "Captive".into()));
        vm.task_vanish.insert("Free".into(), 1);
        vm.exec(0, 0);
        assert_eq!(vm.task_targets.keys().collect::<Vec<_>>(), ["Free#1"]);
        assert!(vm.task_vanish.is_empty());
    }

    /// An actor that is no character, teleported, is where it was moved to.
    #[test]
    fn teleported_actor_moves() {
        use dhcook::format::{KActor, KLink, KVar};
        let mut g = Graph::default();
        g.actors.push(KActor { class: "DisTrigger".into(), position: [1.0, 2.0, 3.0], ..Default::default() });
        g.actors.push(KActor { class: "TargetPoint".into(), position: [10.0, 0.0, -5.0], ..Default::default() });
        for a in 0..2 {
            g.vars.push(KVar { class: "SeqVar_Object".into(), props: [("ObjValue".to_string(), KVal::Actor(a))].into_iter().collect(), ..Default::default() });
        }
        g.ops.push(KOp {
            class: "SeqAct_Teleport".into(),
            inputs: vec![KInput { desc: "In".into(), ..Default::default() }],
            vars: vec![KLink { desc: "Target".into(), vars: vec![0], write: false }, KLink { desc: "Destination".into(), vars: vec![1], write: false }],
            ..Default::default()
        });
        let mut vm = Vm::new(Arc::new(g), &[]);
        assert_eq!(vm.pos_of(&Val::Actor(0)), Some(Vec3::new(1.0, 2.0, 3.0)));
        vm.exec(0, 0);
        assert_eq!(vm.pos_of(&Val::Actor(0)), Some(Vec3::new(10.0, 0.0, -5.0)));
    }

    /// What the scripts destroyed is destroyed again as a save's state goes back, and only that:
    /// not what this start-up destroyed.
    #[test]
    fn destroyed_actors_stay_gone_after_a_load() {
        use dhcook::format::{KActor, KLink, KVar};
        let mut g = Graph::default();
        for a in 0..2 {
            g.actors.push(KActor { class: "DishonoredUsableObject".into(), ..Default::default() });
            g.vars.push(KVar { class: "SeqVar_Object".into(), props: [("ObjValue".to_string(), KVal::Actor(a))].into_iter().collect(), ..Default::default() });
            g.ops.push(KOp {
                class: "SeqAct_Destroy".into(),
                inputs: vec![KInput { desc: "In".into(), ..Default::default() }],
                vars: vec![KLink { desc: "Target".into(), vars: vec![a], write: false }],
                ..Default::default()
            });
        }
        let g = Arc::new(g);
        let mut played = Vm::new(g.clone(), &[]);
        played.exec(0, 0);
        let save = played.save_state();
        let mut vm = Vm::new(g, &[]);
        vm.exec(1, 0);
        assert!(vm.restore_state(save));
        let gone: Vec<&Val> = vm.effects.iter().filter_map(|e| if let Effect::Destroy(v) = e { Some(v) } else { None }).collect();
        assert_eq!(gone, [&Val::Actor(0)]);
        assert!(vm.restored);
    }

    /// A disposition's side named on the op itself, not linked, counts; a linked one comes first.
    #[test]
    fn dispositions_take_the_sides_set_on_the_op() {
        use dhcook::format::{KActor, KLink, KVar};
        let mut g = Graph::default();
        g.actors.push(KActor { spawner: Some(0), ..Default::default() });
        g.vars.push(KVar { class: "SeqVar_Object".into(), props: [("ObjValue".to_string(), KVal::Actor(0))].into_iter().collect(), ..Default::default() });
        let own = |k: &str| (k.to_string(), KVal::List(vec![KVal::Str("Factions.Guards".into())]));
        g.ops.push(KOp {
            class: "DisSeqAct_SetDisposition".into(),
            props: [own("Targets"), own("m_Recipients")].into_iter().collect(),
            vars: vec![KLink { desc: "Recipients".into(), vars: vec![0], write: false }],
            ..Default::default()
        });
        let mut vm = Vm::new(Arc::new(g), &[]);
        vm.exec(0, 0);
        let Some(crate::script_world::AiFx::Disposition { targets, recipients, .. }) = vm.ai_fx.last() else { panic!("no disposition set") };
        assert_eq!(*targets, [Val::Str("Factions.Guards".into())]);
        assert_eq!(*recipients, [Val::Actor(0)]);
    }

    /// A key taken and given back at once stays on the ring.    #[test]
    fn a_key_taken_then_given_stays() {
        let mut g = Graph::default();
        let key = |class: &str| KOp {
            class: class.into(),
            inputs: vec![KInput { desc: "In".into(), ..Default::default() }],
            props: [("m_Name".to_string(), KVal::Str("Sewer Access Key".into()))].into_iter().collect(),
            ..Default::default()
        };
        g.ops.push(key("DisSeqAct_RemoveKey"));
        g.ops.push(key("DisSeqAct_AddKey"));
        let mut vm = Vm::new(Arc::new(g), &[]);
        vm.exec(0, 0);
        vm.exec(1, 0);
        assert!(vm.keys_taken.is_empty());
        assert!(vm.effects.iter().any(|e| matches!(e, Effect::Key(k) if k == "Sewer Access Key")));
    }

    /// An objective given registers its tasks: those starting under way raise their state's
    /// change ("Active"), those starting inactive don't; setting a task to the state it is in
    /// raises nothing.
    #[test]
    fn giving_an_objective_tells_its_active_tasks() {
        use dhcook::format::{KLink, KObjective, KTask, KVar};
        let mut g = Graph::default();
        g.objectives.push(KObjective {
            path: "Obj".into(),
            tasks: vec![
                KTask { path: "Obj.A".into(), initial: Some("DTS_Inactive".into()), ..Default::default() },
                KTask { path: "Obj.B".into(), hidden: true, ..Default::default() },
            ],
            ..Default::default()
        });
        let var = |class: &str, k: &str, v: &str| KVar { class: class.into(), props: [(k.to_string(), KVal::Str(v.into()))].into_iter().collect(), ..Default::default() };
        g.vars.push(var("SeqVar_Object", "ObjValue", "Obj"));
        g.vars.push(var("DisSeqVar_Task", "m_pDummyTask", "Obj.B"));
        g.ops.push(KOp {
            class: "DisSeqAct_AddObjective".into(),
            inputs: vec![KInput { desc: "In".into(), ..Default::default() }],
            vars: vec![KLink { desc: "Objective".into(), vars: vec![0], write: false }],
            ..Default::default()
        });
        let changed = |task: &str| KOp {
            class: "DisSeqEvent_TaskStateChanged".into(),
            outputs: ["Inactive", "Active", "Completed", "Failed"].iter().map(|d| KOutput { desc: (*d).into(), links: vec![], linked: None }).collect(),
            props: [("m_pTask".to_string(), KVal::Str(task.into())), ("MaxTriggerCount".to_string(), KVal::Int(0))].into_iter().collect(),
            ..Default::default()
        };
        g.ops.push(changed("Obj.A"));
        g.ops.push(changed("Obj.B"));
        g.ops.push(KOp {
            class: "DisSeqAct_SetTaskState".into(),
            inputs: vec![KInput { desc: "In".into(), ..Default::default() }],
            vars: vec![KLink { desc: "Task".into(), vars: vec![1], write: false }],
            props: [("m_TaskState".to_string(), KVal::Str("DTS_Active".into()))].into_iter().collect(),
            ..Default::default()
        });
        let mut vm = Vm::new(Arc::new(g), &[]);
        vm.exec(0, 0);
        assert_eq!((vm.st[1].fired, vm.st[2].fired), (0, 1));
        vm.exec(3, 0);
        assert_eq!(vm.st[2].fired, 1, "already under way");
    }

    /// Giving his things back goes on past "Out (Instant)": "Finished (After Unequip)" with a
    /// backup, "No Backup Found" without.
    #[test]
    fn restoring_the_inventory_finishes() {
        let restore = || KOp {
            class: "DisSeqAct_RestoreInventoryFromBackup".into(),
            inputs: vec![KInput { desc: "In".into(), ..Default::default() }],
            outputs: ["Out (Instant)", "Finished (After Unequip)", "No Backup Found"].iter().enumerate().map(|(k, d)| KOutput { desc: d.to_string(), links: vec![(1 + k as u32, 0, 0.0)], linked: None }).collect(),
            ..Default::default()
        };
        let mut g = Graph::default();
        g.ops.push(restore());
        for _ in 0..3 {
            g.ops.push(KOp { class: "SeqAct_Log".into(), inputs: vec![KInput { desc: "In".into(), ..Default::default() }], ..Default::default() });
        }
        let mut vm = Vm::new(Arc::new(g), &[]);
        vm.has_stash = true;
        vm.exec(0, 0);
        assert_eq!(vm.queue.drain(..).map(|q| q.0).collect::<Vec<_>>(), [1, 2]);
        assert!(!vm.has_stash);
        vm.exec(0, 0);
        assert_eq!(vm.queue.drain(..).map(|q| q.0).collect::<Vec<_>>(), [1, 3]);
    }

    /// An empty object list gives no object: a loop taking entries at random until none is left
    /// ends.
    #[test]
    fn an_empty_object_list_gives_none() {
        use dhcook::format::{KLink, KVar};
        let mut g = Graph::default();
        g.vars.push(KVar { class: "SeqVar_ObjectList".into(), ..Default::default() });
        g.vars.push(KVar { class: "SeqVar_Object".into(), props: [("ObjValue".to_string(), KVal::Actor(0))].into_iter().collect(), ..Default::default() });
        g.actors.push(Default::default());
        g.ops.push(KOp {
            class: "SeqAct_AccessObjectList".into(),
            inputs: ["Random", "First", "Last", "At Index"].iter().map(|d| KInput { desc: d.to_string(), ..Default::default() }).collect(),
            vars: vec![KLink { desc: "Object List".into(), vars: vec![0], write: false }, KLink { desc: "Output Object".into(), vars: vec![1], write: true }],
            ..Default::default()
        });
        // (and an empty object is an empty object)
        g.vars.push(KVar { class: "SeqVar_Object".into(), ..Default::default() });
        g.ops.push(KOp {
            class: "SeqCond_CompareObject".into(),
            inputs: vec![KInput { desc: "In".into(), ..Default::default() }],
            outputs: ["A == B", "A != B"].iter().enumerate().map(|(k, d)| KOutput { desc: d.to_string(), links: vec![(2 + k as u32, 0, 0.0)], linked: None }).collect(),
            vars: vec![KLink { desc: "A".into(), vars: vec![1], write: false }, KLink { desc: "B".into(), vars: vec![2], write: false }],
            ..Default::default()
        });
        for _ in 0..2 {
            g.ops.push(KOp { class: "SeqAct_Log".into(), inputs: vec![KInput { desc: "In".into(), ..Default::default() }], ..Default::default() });
        }
        let mut vm = Vm::new(Arc::new(g), &[]);
        assert!(matches!(vm.vals[1], Val::Actor(0)));
        vm.exec(1, 0);
        assert_eq!(vm.queue.drain(..).map(|q| q.0).collect::<Vec<_>>(), [3], "an object isn't none");
        vm.exec(0, 0);
        assert!(matches!(vm.vals[1], Val::None), "the last object stayed");
        vm.queue.clear();
        vm.exec(1, 0);
        assert_eq!(vm.queue.drain(..).map(|q| q.0).collect::<Vec<_>>(), [2], "none is none");
    }

    /// A scripts' own usable object they unlock, whose use answers "Used But Locked", starts
    /// locked; used locked, it answers so and nothing else; unlocked, it is used.
    #[test]
    fn scripted_usables_the_scripts_unlock_start_locked() {
        use dhcook::format::{KActor, KLink, KVar};
        let mut g = Graph::default();
        g.actors.push(KActor { name: "DishonoredUsableObject_11".into(), class: "DishonoredUsableObject".into(), ..Default::default() });
        g.actors.push(KActor { name: "DishonoredUsableObject_12".into(), class: "DishonoredUsableObject".into(), ..Default::default() });
        let used = |a: u32| KOp {
            class: "DisSeqEvent_Used".into(),
            outputs: ["USED", "Used But Locked"].iter().enumerate().map(|(k, d)| KOutput { desc: d.to_string(), links: vec![(2 + k as u32, 0, 0.0)], linked: None }).collect(),
            props: [("Originator".to_string(), KVal::Actor(a))].into_iter().collect(),
            ..Default::default()
        };
        g.ops.push(used(0));
        g.ops.push(used(1));
        for _ in 0..2 {
            g.ops.push(KOp { class: "SeqAct_Log".into(), inputs: vec![KInput { desc: "In".into(), ..Default::default() }], ..Default::default() });
        }
        // (the scripts unlock the first; the second they never touch)
        g.vars.push(KVar { class: "SeqVar_Object".into(), props: [("ObjValue".to_string(), KVal::Actor(0))].into_iter().collect(), ..Default::default() });
        g.ops.push(KOp {
            class: "DisSeqAct_Lock".into(),
            inputs: vec![KInput { desc: "Lock".into(), ..Default::default() }, KInput { desc: "Unlock".into(), ..Default::default() }],
            vars: vec![KLink { desc: "Target".into(), vars: vec![0], write: false }],
            ..Default::default()
        });
        g.ops.push(KOp { class: "SeqEvent_RemoteEvent".into(), outputs: vec![KOutput { desc: "Out".into(), links: vec![(4, 1, 0.0)], linked: None }], ..Default::default() });
        let locked = scripted_locks_at_start(&g);
        assert_eq!(locked.into_iter().collect::<Vec<_>>(), vec![0]);
    }

    /// A usable whose use asks the campaign scripts for a map change (`ChangeLvl_*`) is a way
    /// out, as one that sets the travel destination itself; one that raises another event isn't.
    #[test]
    fn change_level_events_make_ways_out() {
        use dhcook::format::KActor;
        let mut g = Graph::default();
        g.actors.push(KActor::default());
        g.actors.push(KActor::default());
        let used = |a: u32, to: u32| KOp {
            class: "DisSeqEvent_Used".into(),
            outputs: vec![KOutput { desc: "USED".into(), links: vec![(to, 0, 0.0)], linked: None }],
            props: [("Originator".to_string(), KVal::Actor(a))].into_iter().collect(),
            ..Default::default()
        };
        let remote = |n: &str| KOp {
            class: "SeqAct_ActivateRemoteEvent".into(),
            inputs: vec![KInput { desc: "In".into(), ..Default::default() }],
            props: [("EventName".to_string(), KVal::Str(n.into()))].into_iter().collect(),
            ..Default::default()
        };
        g.ops.push(used(0, 2));
        g.ops.push(used(1, 3));
        g.ops.push(remote("ChangeLvl_fromStreetSewer_toHub7"));
        g.ops.push(remote("OpenTheGate"));
        let out = travel_actors(&g);
        assert_eq!(out.into_iter().collect::<Vec<_>>(), vec![0]);
    }

    /// The scripts' damage is told to the target's damage events as it is dealt: an event the
    /// scripts attach just after it doesn't hear it, and hears the next.
    #[test]
    fn scripted_damage_is_heard_only_by_the_events_attached_before_it() {
        use dhcook::format::{KActor, KLink, KVar};
        let mut g = Graph::default();
        g.actors.push(KActor { spawner: Some(0), ..Default::default() });
        g.vars.push(KVar { class: "SeqVar_Object".into(), props: [("ObjValue".to_string(), KVal::Actor(0))].into_iter().collect(), ..Default::default() });
        let target = |d: &str| vec![KLink { desc: d.into(), vars: vec![0], write: false }];
        g.ops.push(KOp {
            class: "SeqAct_ModifyHealth".into(),
            inputs: vec![KInput { desc: "In".into(), ..Default::default() }],
            outputs: vec![KOutput { desc: "Out".into(), links: vec![(1, 0, 0.0)], linked: None }],
            vars: target("Target"),
            props: [("Amount".to_string(), KVal::Float(1.0))].into_iter().collect(),
            ..Default::default()
        });
        g.ops.push(KOp {
            class: "SeqAct_AttachToEvent".into(),
            inputs: vec![KInput { desc: "In".into(), ..Default::default() }],
            vars: target("Attachee"),
            props: [("EventLinks".to_string(), KVal::List(vec![KVal::Op(2)]))].into_iter().collect(),
            ..Default::default()
        });
        g.ops.push(KOp {
            class: "SeqEvent_TakeDamage".into(),
            outputs: vec![KOutput { desc: "Out".into(), links: vec![(3, 0, 0.0)], linked: None }],
            props: [("DamageThreshold".to_string(), KVal::Float(1.0)), ("bPlayerOnly".to_string(), KVal::Bool(false))].into_iter().collect(),
            ..Default::default()
        });
        g.ops.push(KOp { class: "SeqAct_Log".into(), inputs: vec![KInput { desc: "In".into(), ..Default::default() }], ..Default::default() });
        let mut vm = Vm::new(Arc::new(g), &[]);
        vm.exec(0, 0);
        vm.pump();
        assert_eq!(vm.st[2].fired, 0, "attached after the blow");
        assert!(vm.events_of.get(&0).is_some_and(|e| e.contains(&2)), "attached: {:?}", vm.events_of);
        vm.exec(0, 0);
        assert_eq!(vm.st[2].fired, 1, "the next blow");
    }

    /// Bent time holds the scripts' delays and links' delays at the world's pace, those marked
    /// `m_bAlwaysOutOfBendTime` going on at Corvo's.
    #[test]
    fn delays_keep_the_world_pace_unless_out_of_bend_time() {
        let mut g = Graph::default();
        let delay = |flag: bool| KOp {
            class: "SeqAct_Delay".into(),
            inputs: vec![KInput { desc: "Start".into(), ..Default::default() }],
            outputs: vec![KOutput { desc: "Finished".into(), links: vec![(2, 0, 0.0)], linked: None }],
            props: [("Duration".to_string(), KVal::Float(1.0)), ("m_bAlwaysOutOfBendTime".to_string(), KVal::Bool(flag))].into_iter().collect(),
            ..Default::default()
        };
        g.ops.push(delay(false));
        g.ops.push(delay(true));
        g.ops.push(KOp { class: "SeqAct_Log".into(), inputs: vec![KInput { desc: "In".into(), ..Default::default() }], ..Default::default() });
        // (a log out of bent time, reached over a linked delay of 1 s, and one in it)
        let mut flagged_log = KOp { class: "SeqAct_Log".into(), inputs: vec![KInput { desc: "In".into(), ..Default::default() }], ..Default::default() };
        flagged_log.props.insert("m_bAlwaysOutOfBendTime".into(), KVal::Bool(true));
        g.ops.push(flagged_log);
        g.ops.push(KOp { class: "SeqAct_Log".into(), inputs: vec![KInput { desc: "In".into(), ..Default::default() }], ..Default::default() });
        g.ops.push(KOp { class: "SeqAct_Log".into(), outputs: vec![KOutput { desc: "Out".into(), links: vec![(3, 0, 1.0), (4, 0, 1.0)], linked: None }], ..Default::default() });
        let mut vm = Vm::new(Arc::new(g), &[]);
        vm.exec(0, 0);
        vm.exec(1, 0);
        vm.fire(5, 0);
        vm.queue.clear();
        // Bend Time at its second level: the world stopped, Corvo at 0.9
        let mut reached: Vec<u32> = Vec::new();
        for _ in 0..20 {
            vm.tick_dilated(0.1, 0.0, 0.9);
            reached.extend(vm.queue.drain(..).map(|q| q.0));
        }
        reached.sort();
        assert_eq!(reached, [2, 3], "only the ops out of bent time went on");
        reached.clear();
        for _ in 0..12 {
            vm.tick_dilated(0.1, 1.0, 1.0);
            reached.extend(vm.queue.drain(..).map(|q| q.0));
        }
        reached.sort();
        assert_eq!(reached, [2, 4], "the world's go on once time is itself again");
    }

    /// A scene's event tracks fire as their flags say: played forwards only those that fire
    /// forwards, skipped only those that fire when jumped over.
    #[test]
    fn event_tracks_fire_as_their_flags_say() {
        use dhcook::format::{KInterpGroup, KLink, KMatinee, KTrack, KVar};
        let scene = || {
            let mut g = Graph::default();
            let outputs = ["Completed", "Fwd", "NotFwd", "Jump"];
            g.ops.push(KOp {
                class: "SeqAct_Interp".into(),
                inputs: ["Play", "Reverse", "Stop", "Pause", "Change Dir"].iter().map(|d| KInput { desc: d.to_string(), ..Default::default() }).collect(),
                outputs: outputs.iter().enumerate().map(|(i, d)| KOutput { desc: d.to_string(), links: if i > 0 { vec![(i as u32, 0, 0.0)] } else { vec![] }, linked: None }).collect(),
                vars: vec![KLink { desc: "Data".into(), vars: vec![0], write: false }],
                ..Default::default()
            });
            for _ in 0..3 {
                g.ops.push(KOp { class: "SeqAct_Log".into(), ..Default::default() });
            }
            g.vars.push(KVar { class: "InterpData".into(), props: [("InterpLength".to_string(), KVal::Float(3.0)), ("Matinee".to_string(), KVal::Int(0))].into_iter().collect(), ..Default::default() });
            let tracks = vec![
                KTrack::EventFlags(vec![(1.0, "Fwd".into())], [true, true, false]),
                KTrack::EventFlags(vec![(1.0, "NotFwd".into())], [false, true, false]),
                KTrack::EventFlags(vec![(1.0, "Jump".into())], [true, true, true]),
            ];
            g.matinees.push(KMatinee { length: 3.0, cuts: vec![(0.0, "Cam".into())], groups: vec![KInterpGroup { name: "Cam".into(), tracks, ..Default::default() }], ..Default::default() });
            let mut vm = Vm::new(Arc::new(g), &[]);
            vm.exec(0, 0);
            vm.tick(0.1);
            vm.queue.clear();
            vm
        };
        let fired = |vm: &Vm| {
            let mut v: Vec<u32> = vm.queue.iter().map(|q| q.0).filter(|o| *o > 0).collect();
            v.sort();
            v
        };
        let mut played = scene();
        for _ in 0..15 {
            played.tick(0.1);
        }
        assert_eq!(fired(&played), [1, 3]);
        let mut skipped = scene();
        skipped.skip_cinematics();
        assert_eq!(fired(&skipped), [3]);
    }

    #[test]
    fn get_property_reads_corvos_health_into_its_int() {
        use dhcook::format::{KLink, KVar};
        let mut g = Graph::default();
        g.ops.push(KOp {
            class: "SeqAct_GetProperty".into(),
            props: [("PropertyName".to_string(), KVal::Str("Health".into()))].into_iter().collect(),
            vars: vec![KLink { desc: "Target".into(), vars: vec![0], write: false }, KLink { desc: "Int".into(), vars: vec![1], write: true }],
            ..Default::default()
        });
        g.vars.push(KVar { class: "SeqVar_Player".into(), ..Default::default() });
        g.vars.push(KVar { class: "SeqVar_Int".into(), ..Default::default() });
        let mut vm = Vm::new(Arc::new(g), &[]);
        vm.readings.0 = 42.4;
        vm.exec(0, 0);
        assert!(matches!(vm.value(1), Val::Int(42)));
    }

    #[test]
    fn a_switch_with_auto_disable_fires_each_link_once() {
        let mut vm = switch("SeqAct_Switch", 2, &[("LinkCount", KVal::Int(2)), ("bLooping", KVal::Bool(true)), ("bAutoDisableLinks", KVal::Bool(true))]);
        let mut fired = Vec::new();
        for _ in 0..4 {
            vm.queue.clear();
            vm.exec(0, 0);
            fired.extend(vm.queue.iter().map(|q| q.0));
        }
        assert_eq!(fired, vec![1, 2]);
    }
}

#[cfg(test)]
mod conversation_tests {
    use super::*;
    use dhcook::format::{KActor, KBranch, KConversation, KDialogNode, KDialogNodeKind, KDialogStep as S, KDialogTree};

    /// A character (actor 0) a metre from the player, with one conversation: two lines, then its
    /// "Interrupted" and "Player Walked Away" ways.
    fn speaker(near: Option<f32>) -> Vm {
        let mut g = Graph::default();
        g.actors.push(KActor { spawner: Some(1), ..Default::default() });
        let line = |t: &str| S::Line(t.into(), 0);
        g.dialog_trees.push(KDialogTree {
            path: "Tree".into(),
            conversations: vec![KConversation {
                label: "Talk".into(),
                steps: vec![line("one"), line("two"), S::End, line("interrupted"), S::End, line("walked away"), S::End],
                interrupted: Some(3),
                walked_away: Some(5),
                near,
                blocking: true,
                ..Default::default()
            }],
            nodes: vec![KDialogNode { kind: KDialogNodeKind::Conversation(0), outs: Vec::new() }],
        });
        let mut vm = Vm::new(Arc::new(g), &[]);
        vm.player_pos = Some(Vec3::ZERO);
        vm.speaker_pos.insert(0, Vec3::X);
        vm
    }

    fn said(vm: &mut Vm) -> Vec<String> {
        vm.effects.drain(..).filter_map(|e| if let Effect::Line(t, ..) = e { Some(t) } else { None }).collect()
    }

    #[test]
    fn a_line_carries_its_voice_radius_and_list() {
        let mut vm = speaker(None);
        let tree = Arc::get_mut(&mut vm.g).unwrap().dialog_trees.get_mut(0).unwrap();
        tree.conversations[0].steps = vec![S::Reach(45.0, false), S::Line("bark".into(), 0), S::Line("main".into(), 0), S::End];
        vm.start_conversation(0, 0, 0);
        vm.tick_conversations(0.1);
        vm.tick_conversations(60.0);
        let reach: Vec<(f32, bool)> = vm.effects.drain(..).filter_map(|e| if let Effect::Line(_, _, _, r) = e { Some(r) } else { None }).collect();
        assert_eq!(reach, [(45.0, false), (30.0, true)]);
    }

    /// A line is said to whom it names, looking as it says, till the next; the next waits out its
    /// end's delay; and the one having the conversation isn't to be talked to meanwhile.
    #[test]
    fn a_line_is_said_to_someone_and_may_hold_back_the_next() {
        let mut vm = speaker(None);
        let tree = &mut Arc::get_mut(&mut vm.g).unwrap().dialog_trees[0];
        tree.conversations[0].steps = vec![S::To(2, 3), S::Line("one".into(), 0), S::Pause(5.0), S::To(-1, 5), S::Line("two".into(), 0), S::End];
        vm.start_conversation(0, 0, 0);
        vm.tick_conversations(0.1);
        assert_eq!(vm.addressing().get(&1), Some(&(Some(None), 3)));
        assert!(!vm.talkable(0));
        // (the first said, its delay begun)
        vm.tick_conversations(10.0);
        vm.tick_conversations(4.0);
        assert_eq!(said(&mut vm), ["one"]);
        vm.tick_conversations(1.1);
        vm.tick_conversations(0.1);
        assert_eq!(said(&mut vm), ["two"]);
        assert_eq!(vm.addressing().get(&1), Some(&(None, 5)));
    }

    /// A way ending at a reference to another conversation goes on as that one, its lines and
    /// its own ways; one broken off doesn't.
    #[test]
    fn a_conversation_goes_on_as_the_one_it_names() {
        let mut vm = speaker(None);
        let tree = &mut Arc::get_mut(&mut vm.g).unwrap().dialog_trees[0];
        tree.conversations[0].steps = vec![S::Line("one".into(), 0), S::Goto("Next".into()), S::Line("interrupted".into(), 0), S::Goto("Next".into())];
        tree.conversations[0].interrupted = Some(2);
        tree.conversations.push(KConversation { label: "Next".into(), path: "Next".into(), steps: vec![S::Line("next".into(), 0), S::End], ..Default::default() });
        vm.start_conversation(0, 0, 0);
        for _ in 0..4 {
            vm.tick_conversations(60.0);
        }
        assert_eq!(said(&mut vm), ["one", "next"]);
        assert!(vm.fired_convs.contains("Next"));
        assert!(vm.convs.is_empty());
        // (broken off: its "Interrupted" way says its line and ends there)
        vm.start_conversation(0, 0, 0);
        vm.tick_conversations(0.1);
        vm.speaker_busy.insert(0, Busy::Down);
        for _ in 0..4 {
            vm.tick_conversations(60.0);
        }
        assert_eq!(said(&mut vm), ["one"]);
        assert!(vm.convs.is_empty());
    }

    /// Seen at one of the things a tree's hook minds, the speaker takes that thing's way; at
    /// another, the way past them; unseen, nothing.
    #[test]
    fn a_witness_minds_the_things_its_hook_names() {
        use dhcook::format::KHookPoll;
        let mut vm = speaker(None);
        let g = Arc::get_mut(&mut vm.g).unwrap();
        g.actors.push(KActor { name: "Painting".into(), ..Default::default() });
        g.actors.push(KActor { name: "Apple".into(), ..Default::default() });
        g.dialog_trees[0].nodes = vec![
            KDialogNode { kind: KDialogNodeKind::Hook { hook: "DDH_WITNESSED_INTERACTION".into(), inputs: Vec::new(), poll: Some(KHookPoll::Witness(vec!["Painting".into()])) }, outs: vec![1, -1] },
            KDialogNode { kind: KDialogNodeKind::Conversation(0), outs: Vec::new() },
        ];
        vm.speaker_tree.insert(0, 0);
        vm.witnessed(1, &[]);
        vm.witnessed(2, &[1]);
        assert!(vm.convs.is_empty());
        vm.witnessed(1, &[1]);
        assert_eq!(vm.convs.len(), 1);
    }

    /// A shared tree's output reaches the event on the tree (`m_pDialogTree`), whoever speaks it,
    /// that speaker its instigator.
    #[test]
    fn a_shared_trees_output_is_heard_from_whoever_speaks_it() {
        use dhcook::format::{KLink, KOp, KOutput, KVar};
        let mut g = Graph::default();
        g.actors.push(KActor { spawner: Some(1), ..Default::default() });
        g.dialog_trees.push(KDialogTree {
            path: "Dlg_Thug.Shared".into(),
            conversations: vec![KConversation { steps: vec![S::Remote("ThugsSecondPush".into())], ..Default::default() }],
            nodes: Vec::new(),
        });
        for tree in ["Dlg_Thug.Shared", "Dlg_Guard.Shared"] {
            let var = g.vars.len() as u32;
            g.vars.push(KVar { class: "SeqVar_Object".into(), ..Default::default() });
            g.ops.push(KOp {
                class: "DisSeqEvent_DialogOutputs".into(),
                outputs: vec![KOutput { desc: "ThugsSecondPush".into(), links: vec![(2 + var, 0, 0.0)], linked: None }],
                vars: vec![KLink { desc: "Instigator".into(), vars: vec![var], write: true }],
                props: [("m_pDialogTree".to_string(), KVal::Str(tree.into())), ("MaxTriggerCount".to_string(), KVal::Int(0))].into_iter().collect(),
                ..Default::default()
            });
        }
        for _ in 0..2 {
            g.ops.push(KOp { class: "SeqAct_Log".into(), ..Default::default() });
        }
        let mut vm = Vm::new(Arc::new(g), &[]);
        vm.start_conversation(0, 0, 0);
        vm.tick_conversations(0.1);
        assert_eq!(vm.queue.iter().map(|q| q.0).collect::<Vec<_>>(), [2]);
        assert_eq!(vm.read(0, "Instigator"), [Val::Actor(0)]);
    }

    /// A one-shot dialogue's conversation is refused only while the character speaking for it is
    /// down, not another it is attached to; one under way breaks off as its speaker falls.
    #[test]
    fn only_its_own_speaker_down_silences_a_one_shot() {
        use dhcook::format::{KDialog, KDialogNode, KDialogNodeKind};
        let mut vm = speaker(None);
        let g = Arc::get_mut(&mut vm.g).unwrap();
        g.dialogs = vec![KDialog { actor: 0, tree: 0, me: Some(1), others: vec![Some(2)] }];
        g.dialog_trees[0].nodes = vec![KDialogNode { kind: KDialogNodeKind::Conversation(0), outs: Vec::new() }];
        g.dialog_trees[0].conversations[0].steps = vec![S::Line("one".into(), 0), S::Line("two".into(), 0), S::End];
        vm.pawn_oneshot.insert(1, 0);
        vm.pawn_oneshot.insert(2, 0);
        vm.walk_speaker = Some(0);
        vm.speaker_busy.insert(2, Busy::Down);
        assert_eq!(vm.walk_tree(0, 0, 0), Some(0), "the other one down");
        vm.start_conversation(0, 0, 0);
        vm.tick_conversations(0.1);
        vm.speaker_busy.insert(1, Busy::Down);
        for _ in 0..4 {
            vm.tick_conversations(60.0);
        }
        assert_eq!(said(&mut vm), ["one"], "its speaker fell");
        assert_eq!(vm.walk_tree(0, 0, 0), None, "its speaker down");
    }

    /// A label passed is remembered: a conversation checking it goes the other way the next time.
    #[test]
    fn a_label_passed_is_remembered() {
        let mut vm = speaker(None);
        let seen = KBranch::Seen { player: false, conv: "Talk".into(), label: "told".into() };
        let cv = &mut Arc::get_mut(&mut vm.g).unwrap().dialog_trees[0].conversations[0];
        cv.path = "Talk".into();
        cv.steps = vec![S::Branch(seen, vec![Some(1), Some(4)]), S::Label("told".into()), S::Line("story".into(), 0), S::End, S::Line("as I said".into(), 0), S::End];
        vm.start_conversation(0, 0, 0);
        for _ in 0..3 {
            vm.tick_conversations(60.0);
        }
        vm.start_conversation(0, 0, 0);
        for _ in 0..3 {
            vm.tick_conversations(60.0);
        }
        assert_eq!(said(&mut vm), ["story", "as I said"]);
        // (and the player's own memory of it, for another speaker's check)
        assert!(vm.condition(&KBranch::Seen { player: true, conv: "Talk".into(), label: "told".into() }, Some(7)) == Some(1));
    }

    /// A conversation takes its speaker only from one that ranks lower.
    #[test]
    fn a_conversation_gives_way_to_one_that_ranks_higher() {
        let mut vm = speaker(None);
        let tree = &mut Arc::get_mut(&mut vm.g).unwrap().dialog_trees[0];
        for (rank, label) in [(3, "Same"), (4, "Higher")] {
            tree.conversations.push(KConversation { label: label.into(), path: label.into(), steps: vec![S::Line(label.into(), 0), S::End], rank, ..Default::default() });
        }
        tree.conversations[0].rank = 3;
        vm.start_conversation(0, 0, 0);
        vm.tick_conversations(0.1);
        vm.start_conversation(0, 0, 1);
        vm.tick_conversations(0.1);
        assert_eq!(said(&mut vm), ["one"], "its like doesn't break it off");
        assert!(!vm.fired_convs.contains("Same"));
        vm.start_conversation(0, 0, 2);
        vm.tick_conversations(0.1);
        assert_eq!(said(&mut vm), ["Higher"]);
    }

    /// A conversation doesn't start with a speaker as it mustn't be.
    #[test]
    fn a_conversation_waits_for_its_speaker_to_be_calm() {
        let mut vm = speaker(None);
        Arc::get_mut(&mut vm.g).unwrap().dialog_trees[0].conversations[0].barred = vec![(0, 1 | 4)];
        vm.walk_speaker = Some(0);
        for (status, starts) in [(0, false), (1, true), (2, false), (3, true)] {
            vm.speaker_status.insert(0, status);
            assert_eq!(vm.walk_tree(0, 0, 0).is_some(), starts, "status {status}");
        }
    }

    /// One that holds its speakers doesn't start with one fighting or searching, unless it says it
    /// may; nor is it had by its label instead.
    #[test]
    fn a_blocking_conversation_waits_for_its_speaker_to_be_free() {
        let mut vm = speaker(None);
        vm.walk_speaker = Some(0);
        for (blocking, while_aware, busy, starts) in [
            (true, false, None, true),
            (true, false, Some(Busy::Noticing), false),
            (true, false, Some(Busy::Fighting), false),
            (true, true, Some(Busy::Noticing), true),
            (true, true, Some(Busy::Fighting), true),
            (false, false, Some(Busy::Noticing), true),
        ] {
            let cv = &mut Arc::get_mut(&mut vm.g).unwrap().dialog_trees[0].conversations[0];
            (cv.blocking, cv.while_aware) = (blocking, while_aware);
            cv.label = "Halt".into();
            match busy {
                Some(b) => vm.speaker_busy.insert(0, b),
                None => vm.speaker_busy.remove(&0),
            };
            let case = format!("blocking {blocking}, may {while_aware}, busy {}", busy.is_some());
            assert_eq!(vm.walk_tree(0, 0, 0).is_some(), starts, "{case}");
            assert_eq!(vm.enter_tree(0, "Halt").is_some(), starts, "by its label: {case}");
        }
    }

    /// "Talk" is offered only where the "player used" hook leads to words now.
    #[test]
    fn talk_is_offered_only_where_it_leads_to_words() {
        use dhcook::format::{KDialogNode, KDialogNodeKind as K};
        let mut vm = speaker(None);
        let t = &mut Arc::get_mut(&mut vm.g).unwrap().dialog_trees[0];
        t.nodes = vec![
            KDialogNode { kind: K::Hook { hook: "DDH_PLAYER_USED".into(), inputs: Vec::new(), poll: None }, outs: vec![1] },
            KDialogNode { kind: K::StoryFlag("met".into()), outs: vec![-1, 2] },
            KDialogNode { kind: K::Conversation(0), outs: vec![] },
        ];
        vm.speaker_tree.insert(0, 0);
        assert!(!vm.talkable(0));
        vm.flags.insert("met".into(), true);
        assert!(vm.talkable(0));
        assert!(vm.convs.is_empty(), "asking starts nothing");
    }

    /// One that must have its speakers in sight of each other doesn't start with a wall between.
    #[test]
    fn a_conversation_waits_for_its_speakers_to_see_each_other() {
        let mut vm = speaker(None);
        Arc::get_mut(&mut vm.g).unwrap().dialog_trees[0].conversations[0].barred = vec![(1, 8)];
        vm.conv_partner.insert(0, 9);
        vm.walk_speaker = Some(0);
        assert!(vm.walk_tree(0, 0, 0).is_some());
        vm.speakers_apart.insert((0, 9));
        assert!(vm.walk_tree(0, 0, 0).is_none());
    }

    /// A conversation holds the player's view on its speaker until it lets go or ends.
    #[test]
    fn a_conversation_holds_the_view_on_its_speaker() {
        let mut vm = speaker(None);
        let look = S::LookAt { speaker: Some(0), at: None, blend: 0.4, limits: Some([12.0, 6.0]), zoom: None, duration: None };
        Arc::get_mut(&mut vm.g).unwrap().dialog_trees[0].conversations[0].steps = vec![look, S::Line("one".into(), 0), S::StopLook, S::Line("two".into(), 0), S::End];
        vm.start_conversation(0, 0, 0);
        vm.tick_conversations(0.1);
        let l = vm.conv_look.clone().expect("held");
        assert_eq!(l.speaker, Some(0));
        assert!((l.limits.unwrap().0 - 12f32.to_radians()).abs() < 1e-5);
        vm.tick_conversations(60.0);
        assert!(vm.conv_look.is_none(), "let go");
        // (and with its conversation's end)
        vm.convs.clear();
        Arc::get_mut(&mut vm.g).unwrap().dialog_trees[0].conversations[0].steps = vec![S::LookAt { speaker: Some(0), at: None, blend: 0.4, limits: None, zoom: None, duration: None }, S::Line("one".into(), 0), S::End];
        vm.start_conversation(0, 0, 0);
        vm.tick_conversations(0.1);
        assert!(vm.conv_look.is_some());
        for _ in 0..3 {
            vm.tick_conversations(60.0);
        }
        assert!(vm.conv_look.is_none());
    }

    #[test]
    fn a_soiree_holds_a_blocking_conversation_and_is_skipped_in_another() {
        for blocking in [true, false] {
            let mut vm = speaker(None);
            let cv = &mut Arc::get_mut(&mut vm.g).unwrap().dialog_trees[0].conversations[0];
            cv.steps = vec![S::Matinee("none".into()), S::Line("after".into(), 0), S::End];
            cv.blocking = blocking;
            vm.start_conversation(0, 0, 0);
            vm.tick_conversations(0.1);
            // (no such matinee here: a blocking one goes on once its start has passed)
            assert_eq!(said(&mut vm).len(), if blocking { 0 } else { 1 });
            vm.tick_conversations(0.6);
            vm.tick_conversations(0.1);
            if blocking {
                assert_eq!(said(&mut vm), ["after"]);
            }
        }
    }

    #[test]
    fn subtitles_go_by_voice_radius_main_first() {
        let line = |text: &str, d: f32, radius: f32, main: bool| Said { text: text.into(), left: 1.0, total: 1.0, by: Some((None, Vec3::new(d, 0.0, 0.0))), radius, main, priority: false };
        let weight = |s: &Said| 1.0 - s.by.unwrap().1.x / s.radius;
        // the nearer for its radius; none beyond it
        let said = [line("far", 20.0, 30.0, true), line("near", 10.0, 45.0, true)];
        assert_eq!(choose_subtitle(&said, 2, weight).as_deref(), Some("near"));
        assert_eq!(choose_subtitle(&[line("out", 31.0, 30.0, true)], 2, weight), None);
        // a main line before a nearer secondary one; the secondary alone, all speeches only
        let said = [line("bark", 1.0, 45.0, false), line("talk", 25.0, 30.0, true)];
        assert_eq!(choose_subtitle(&said, 2, weight).as_deref(), Some("talk"));
        assert_eq!(choose_subtitle(&said[..1], 2, weight).as_deref(), Some("bark"));
        assert_eq!(choose_subtitle(&said[..1], 1, weight), None);
        assert_eq!(choose_subtitle(&said, 0, weight), None);
    }

    /// A long line comes in parts, broken between words, one after another as its voice goes.
    #[test]
    fn a_long_subtitle_comes_in_parts() {
        assert_eq!(subtitle_part("Short.", 0.9), "Short.");
        let words: Vec<String> = (100..180).map(|i| format!("w{i}")).collect();
        let text = words.join(" ");
        let parts: Vec<&str> = (0..100).map(|i| subtitle_part(&text, i as f32 / 100.0)).collect();
        assert!(parts.iter().all(|p| p.chars().count() <= SUBTITLE_CHARS && p.starts_with('w') && p.len() % 5 == 4));
        assert_eq!((parts[0], parts[99]), (&text[..154], &text[310..]));
        assert_eq!(parts.iter().filter(|p| **p == parts[0]).count(), 39);
        // (no space to break at, and letters of more than a byte)
        assert_eq!(subtitle_part(&"\u{e9}".repeat(200), 0.0).chars().count(), SUBTITLE_CHARS);
    }

    #[test]
    fn a_speaker_turning_to_fight_says_its_interrupted_line_and_stops() {
        let mut vm = speaker(None);
        vm.start_conversation(0, 0, 0);
        vm.tick_conversations(0.1);
        assert_eq!(said(&mut vm), ["one"]);
        vm.speaker_busy.insert(0, Busy::Fighting);
        vm.tick_conversations(0.1);
        assert_eq!(said(&mut vm), ["interrupted"]);
        vm.tick_conversations(60.0);
        assert!(said(&mut vm).is_empty());
        assert!(vm.convs.is_empty());
    }

    /// Talk the scripts begin goes on through a fight unless it holds its speakers or is told to
    /// stop; a bark's ends.
    #[test]
    fn a_fight_ends_scripted_talk_only_where_it_holds_its_speakers_or_says_so() {
        use dhcook::format::{KDialogNode, KDialogNodeKind as K};
        for (hook, blocking, told, ends) in [
            ("DDH_KISMET_ACTIVATED", false, false, false),
            ("DDH_KISMET_ACTIVATED", true, false, true),
            ("DDH_KISMET_ACTIVATED", false, true, true),
            ("DDH_PATROL_MISC", false, false, true),
        ] {
            let mut vm = speaker(None);
            let t = &mut Arc::get_mut(&mut vm.g).unwrap().dialog_trees[0];
            t.nodes = vec![KDialogNode { kind: K::Hook { hook: hook.into(), inputs: Vec::new(), poll: None }, outs: vec![1] }, KDialogNode { kind: K::Conversation(0), outs: vec![] }];
            (t.conversations[0].blocking, t.conversations[0].stop_for_combat) = (blocking, told);
            vm.start_conversation(0, 0, 0);
            vm.tick_conversations(0.1);
            assert_eq!(said(&mut vm), ["one"]);
            vm.speaker_busy.insert(0, Busy::Fighting);
            vm.tick_conversations(0.1);
            assert_eq!(said(&mut vm).contains(&"interrupted".to_string()), ends, "{hook} {blocking} {told}");
        }
    }

    /// The scene a conversation plays breaks off with it, unless it is told not to.
    #[test]
    fn a_conversation_breaking_off_takes_its_scene_with_it() {
        use dhcook::format::KMatinee;
        for keep in [false, true] {
            let mut vm = speaker(None);
            let g = Arc::get_mut(&mut vm.g).unwrap();
            let op = g.ops.len() as u32;
            let props = keep.then(|| ("m_bShouldNotBeInterruptedByDialog".to_string(), KVal::Bool(true))).into_iter().collect();
            g.ops.push(dhcook::format::KOp { class: "SeqAct_Interp".into(), props, ..Default::default() });
            g.matinees.push(KMatinee { length: 30.0, ..Default::default() });
            vm.start_conversation(0, 0, 0);
            vm.tick_conversations(0.1);
            vm.latent.push(Latent::Interp { op, t: 5.0, len: 30.0, rate: 1.0, looping: false, paused: false, matinee: Some(0), binds: Vec::new(), released: Vec::new(), loops: Vec::new() });
            vm.conv_soiree.insert(0, vec![op]);
            vm.speaker_busy.insert(0, Busy::Fighting);
            vm.tick_conversations(0.1);
            assert_eq!(vm.latent.iter().any(|l| matches!(l, Latent::Interp { op: o, .. } if *o == op)), keep);
            assert_eq!(said(&mut vm).last().map(String::as_str), Some("interrupted"));
        }
    }

    #[test]
    fn a_speaker_killed_says_nothing_more() {
        let mut vm = speaker(None);
        vm.start_conversation(0, 0, 0);
        vm.tick_conversations(0.1);
        assert_eq!(said(&mut vm), ["one"]);
        vm.speaker_busy.insert(0, Busy::Down);
        vm.tick_conversations(0.1);
        vm.tick_conversations(60.0);
        assert!(said(&mut vm).is_empty());
        assert!(vm.convs.is_empty());
    }

    #[test]
    fn a_conversation_begun_in_a_fight_goes_on() {
        let mut vm = speaker(None);
        vm.speaker_busy.insert(0, Busy::Fighting);
        vm.start_conversation(0, 0, 0);
        vm.tick_conversations(0.1);
        vm.tick_conversations(60.0);
        assert_eq!(said(&mut vm), ["one", "two"]);
    }

    #[test]
    fn walking_away_takes_its_own_way_once() {
        let mut vm = speaker(Some(5.0));
        vm.start_conversation(0, 0, 0);
        vm.tick_conversations(0.1);
        assert_eq!(said(&mut vm), ["one"]);
        vm.player_pos = Some(Vec3::new(20.0, 0.0, 0.0));
        vm.tick_conversations(0.1);
        assert_eq!(said(&mut vm), ["walked away"]);
        vm.tick_conversations(60.0);
        assert!(vm.convs.is_empty());
        // a new conversation looks again
        vm.player_pos = Some(Vec3::ZERO);
        vm.start_conversation(0, 0, 0);
        vm.tick_conversations(0.1);
        vm.player_pos = Some(Vec3::new(20.0, 0.0, 0.0));
        vm.tick_conversations(0.1);
        assert_eq!(said(&mut vm), ["one", "walked away"]);
    }

    #[test]
    fn a_conversation_wanting_the_player_near_does_not_start_farther_off() {
        let mut vm = speaker(Some(5.0));
        vm.walk_speaker = Some(0);
        assert_eq!(vm.walk_tree(0, 0, 0), Some(0));
        vm.player_pos = Some(Vec3::new(20.0, 0.0, 0.0));
        assert_eq!(vm.walk_tree(0, 0, 0), None);
    }

    fn picks(vm: &mut Vm, b: &KBranch, n: usize) -> Vec<usize> {
        (0..n)
            .map(|_| {
                let (k, key, st) = vm.pick_branch(b, 0, (0, 0, 0), true).unwrap();
                vm.branches.insert(key, st);
                k
            })
            .collect()
    }

    #[test]
    fn an_in_turn_branch_stays_on_its_last_output_unless_looping() {
        let mut vm = speaker(None);
        assert_eq!(picks(&mut vm, &KBranch::Sequential { count: 3, looping: false, global: false }, 5), [0, 1, 2, 2, 2]);
        let mut vm = speaker(None);
        assert_eq!(picks(&mut vm, &KBranch::Sequential { count: 3, looping: true, global: false }, 5), [0, 1, 2, 0, 1]);
    }

    #[test]
    fn a_shuffled_turn_takes_each_output_once_then_depleted() {
        let mut vm = speaker(None);
        let mut got = picks(&mut vm, &KBranch::Shuffled { count: 4, looping: false, global: true }, 6);
        assert_eq!(&got[4..], [4, 4]);
        got.truncate(4);
        got.sort();
        assert_eq!(got, [0, 1, 2, 3]);
    }

    #[test]
    fn task_and_objective_branches_follow_the_mission() {
        let mut vm = speaker(None);
        let task = KBranch::TaskState("Obj.Task".into());
        let pick = |vm: &Vm, b: &KBranch| vm.pick_branch(b, 0, (0, 0, 0), true).unwrap().0;
        assert_eq!(pick(&vm, &task), 0);
        vm.tasks.insert("Obj.Task".into(), (TaskState::Active, false));
        assert_eq!(pick(&vm, &task), 1);
        vm.tasks.insert("Obj.Task".into(), (TaskState::Completed, false));
        assert_eq!(pick(&vm, &task), 2);
        assert_eq!(pick(&vm, &KBranch::ObjectiveDone("Obj".into())), 0);
        vm.tasks.insert("Obj".into(), (TaskState::Completed, false));
        assert_eq!(pick(&vm, &KBranch::ObjectiveDone("Obj".into())), 1);
        // how the speaker takes the player (unknown: neutral); the one who set it off against
        // the player, the same
        let rel = KBranch::Relationship { a: 0, b: 2 };
        assert_eq!(pick(&vm, &rel), 1);
        vm.speaker_relation.insert(0, 2);
        assert_eq!(pick(&vm, &rel), 2);
        assert_eq!(pick(&vm, &KBranch::Relationship { a: 1, b: 2 }), 0);
        assert_eq!(pick(&vm, &KBranch::HasObjective("Obj".into())), 0);
        vm.objectives.push("Obj".into());
        assert_eq!(pick(&vm, &KBranch::HasObjective("Obj".into())), 1);
    }

    #[test]
    fn a_random_branch_keeping_unique_never_repeats_itself() {
        let mut vm = speaker(None);
        let got = picks(&mut vm, &KBranch::Random { weights: vec![50.0, 50.0], unique: true }, 20);
        // (its last pick starts at output 0)
        assert_eq!(got[0], 1);
        assert!(got.windows(2).all(|w| w[0] != w[1]));
    }
}

/// A look-at hook's watch: the target looked at (none: the look broke, starting it over), since
/// when and whether it fired; the target whose look has lasted its time, once.
fn look_watch(w: &mut Option<(usize, f32, bool)>, looked: Option<usize>, now: f32, need: impl Fn(usize) -> f32) -> Option<usize> {
    let Some(i) = looked else {
        *w = None;
        return None;
    };
    let st = w.get_or_insert((i, now, false));
    if st.0 != i {
        *st = (i, now, false);
    }
    (!st.2 && now - st.1 >= need(i)).then(|| {
        st.2 = true;
        i
    })
}

#[cfg(test)]
mod proximity_tests {
    use super::*;

    #[test]
    fn a_look_held_long_enough_fires_once_until_it_breaks() {
        let mut w = None;
        let need = |_| 2.0;
        let mut fired = Vec::new();
        for (t, looked) in [(0.0, Some(0)), (1.0, Some(0)), (2.1, Some(0)), (3.0, Some(0)), (3.5, None), (4.0, Some(0)), (6.5, Some(0))] {
            if let Some(i) = look_watch(&mut w, looked, t, need) {
                fired.push((t, i));
            }
        }
        assert_eq!(fired, [(2.1, 0), (6.5, 0)]);
    }

    #[test]
    fn an_approach_fires_once_as_the_player_comes_within_each_distance() {
        let edges = [2.0, 5.0, 10.0];
        let mut last = f32::MAX;
        let walk = |last: &mut f32, ds: &[f32], linked: [bool; 3]| ds.iter().map(|d| approach_band(last, *d, edges, linked)).collect::<Vec<_>>();
        // only the medium way linked (the Hound Pits' approaches): within 5 m, once
        assert_eq!(walk(&mut last, &[20.0, 9.0, 6.0, 4.0, 3.0, 1.0], [false, true, false]), [None, None, None, Some(1), None, None]);
        // out within the far edge and back: again
        assert_eq!(walk(&mut last, &[8.0, 4.5], [false, true, false]), [None, Some(1)]);
        // gone beyond the far edge, the distance last seen stands
        assert_eq!(walk(&mut last, &[50.0, 4.0], [false, true, false]), [None, None]);
        let mut last = f32::MAX;
        assert_eq!(walk(&mut last, &[9.0, 4.0, 1.5], [true, true, true]), [Some(2), Some(1), Some(0)]);
    }

    #[test]
    fn loitering_fires_after_the_time_rolled_and_again_while_staying() {
        let mut l = Loiter::default();
        let mut fired = Vec::new();
        for i in 0..200 {
            let t = i as f32 * 0.1;
            if l.update(t, 3.0, 6.0, 5.0, 7.0) {
                fired.push(t);
            }
        }
        assert!(fired.len() >= 2);
        assert!(fired[0] > 5.0 && fired[0] <= 7.2, "{fired:?}");
        // stepping out (or a pause in looking) starts it over
        let mut l = Loiter::default();
        assert!(!(0..40).any(|i| l.update(i as f32 * 0.1, 3.0, 6.0, 5.0, 7.0)));
        l.update(4.0, 8.0, 6.0, 5.0, 7.0);
        assert!(!(41..80).any(|i| l.update(i as f32 * 0.1, 3.0, 6.0, 5.0, 7.0)));
    }
}

#[cfg(test)]
mod tower_save_tests {
    use super::*;

    #[test]
    fn pending_tower_orders_replace_runtime_queues_and_default_for_older_saves() {
        let mut vm = Vm::new(Arc::new(Graph::default()), &[]);
        vm.tower_shots.push(("DisWatchTower_0".into(), Vec3::new(1.0, 2.0, 3.0)));
        vm.tower_cmds.push((vec![Val::Actor(7)], 4, vec![Val::Player]));
        let saved = serde_json::to_value(vm.save_state()).unwrap();
        vm.tower_shots.push(("Unrelated".into(), Vec3::ZERO));
        vm.tower_cmds.clear();
        assert!(vm.restore_state(serde_json::from_value(saved.clone()).unwrap()));
        assert_eq!(vm.tower_shots, vec![("DisWatchTower_0".into(), Vec3::new(1.0, 2.0, 3.0))]);
        assert_eq!(serde_json::to_value(&vm.tower_cmds).unwrap(), saved["tower_cmds"]);
        // Re-loading replaces queues rather than appending the same order again.
        assert!(vm.restore_state(serde_json::from_value(saved.clone()).unwrap()));
        assert_eq!(vm.tower_shots.len(), 1);
        assert_eq!(vm.tower_cmds.len(), 1);
        let mut legacy = saved;
        legacy.as_object_mut().unwrap().remove("tower_shots");
        legacy.as_object_mut().unwrap().remove("tower_cmds");
        assert!(vm.restore_state(serde_json::from_value(legacy).unwrap()));
        assert!(vm.tower_shots.is_empty());
        assert!(vm.tower_cmds.is_empty());
    }

    /// A volume's collision as the scripts set it: kept in saves; touching collides but
    /// blocks nothing; the actor's own default set again forgets the change.
    /// What the scripts have set for good, and where their conversations are, outlive a save.
    #[test]
    fn lasting_script_state_survives_saves() {
        let mut vm = Vm::new(Arc::new(Graph::default()), &[]);
        vm.min_health.insert(1, 5.0);
        vm.conv_soiree.insert(2, vec![8]);
        vm.conv_ending.insert(2);
        vm.walked_away.insert(3);
        vm.pins_pulled.insert(4, vec!["Loop".into()]);
        vm.highlights.insert(5);
        vm.input_off = true;
        let turn = BranchState { last: 2, turn: 3, order: vec![1, 0, 2] };
        vm.branches.insert((u32::MAX, 1, usize::MAX, 4), turn.clone());
        vm.node_time.insert((1, 6), 12.5);
        let saved = serde_json::to_string(&vm.save_state()).unwrap();
        let mut vm = Vm::new(Arc::new(Graph::default()), &[]);
        assert!(vm.restore_state(serde_json::from_str(&saved).unwrap()));
        assert_eq!((vm.min_health.get(&1), vm.conv_soiree.get(&2)), (Some(&5.0), Some(&vec![8])));
        assert!(vm.conv_ending.contains(&2) && vm.walked_away.contains(&3) && vm.highlights.contains(&5) && vm.input_off);
        assert_eq!(vm.pins_pulled.get(&4), Some(&vec!["Loop".to_string()]));
        assert_eq!(vm.branches.get(&(u32::MAX, 1, usize::MAX, 4)), Some(&turn));
        assert_eq!(vm.node_time.get(&(1, 6)), Some(&12.5));
    }

    /// Triggers attached to a character or to what a scene moves stay so over a save.
    #[test]
    fn attached_triggers_survive_saves() {
        let mut vm = Vm::new(Arc::new(Graph::default()), &[]);
        vm.touch_follow.insert(3, (7, Some(Vec3::X)));
        vm.touch_ride.insert(4, (9, Some(Vec3::Y)));
        let saved = serde_json::to_value(vm.save_state()).unwrap();
        vm.touch_follow.clear();
        vm.touch_ride.clear();
        assert!(vm.restore_state(serde_json::from_value(saved.clone()).unwrap()));
        assert_eq!(vm.touch_follow.get(&3), Some(&(7, Some(Vec3::X))));
        assert_eq!(vm.touch_ride.get(&4), Some(&(9, Some(Vec3::Y))));
        // (older saves: none)
        let mut older = saved;
        older.as_object_mut().unwrap().retain(|k, _| !k.starts_with("touch_"));
        assert!(vm.restore_state(serde_json::from_value(older).unwrap()));
        assert!(vm.touch_follow.is_empty() && vm.touch_ride.is_empty());
    }

    #[test]
    fn script_collision_survives_saves_and_reads_by_kind() {
        let mut vm = Vm::new(Arc::new(Graph::default()), &[]);
        assert!(!vm.collides(3, true) && vm.collides(4, false) && vm.blocks(4, false));
        vm.collision.insert(3, "COLLIDE_TouchAll".into());
        vm.collision.insert(4, "COLLIDE_NoCollision".into());
        vm.collision.insert(5, "COLLIDE_BlockMovement".into());
        let saved = serde_json::to_value(vm.save_state()).unwrap();
        vm.collision.clear();
        assert!(vm.restore_state(serde_json::from_value(saved).unwrap()));
        assert!(vm.collides(3, true) && !vm.blocks(3, true));
        assert!(!vm.collides(4, false) && !vm.blocks(4, false));
        assert!(vm.blocks(5, true));
        assert!(!collision_blocks("COLLIDE_BlockGameplay") && collision_blocks("COLLIDE_CustomDefault"));
    }
}

/// The scripts' runtime state in a save game.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct VmSave {
    ops: usize,
    vals: Vec<Val>,
    st: Vec<OpState>,
    queue: Vec<(u32, u32)>,
    timers: Vec<(f32, u32, u32)>,
    latent: Vec<Latent>,
    flags: HashMap<String, bool>,
    objectives: Vec<String>,
    tasks: HashMap<String, (TaskState, bool)>,
    travel: Option<String>,
    convs: Vec<(u32, usize, usize, usize, f32)>,
    time: f32,
    interp_pos: HashMap<u32, f32>,
    events_of: HashMap<u32, Vec<u32>>,
    touching: Vec<u32>,
    /// who those conversations are had with
    #[serde(default)]
    conv_partner: HashMap<u32, u32>,
    /// conversations already played (for those that play once)
    #[serde(default)]
    fired_convs: Vec<String>,
    /// the conversations' labels passed (`Vm::labels`)
    #[serde(default)]
    labels: Vec<(u32, String, String)>,
    /// streamed sublevels not loaded
    #[serde(default)]
    inert: Option<Vec<(u32, u32, String)>>,
    /// tasks' marker targets
    #[serde(default)]
    task_targets: HashMap<String, (u32, String)>,
    /// the scripts' own usable objects locked
    #[serde(default)]
    scripted_locked: Option<Vec<u32>>,
    /// usable objects the scripts turned off (`SeqAct_Toggle`)
    #[serde(default)]
    usables_off: Vec<u32>,
    /// and the actors they moved
    #[serde(default)]
    moved: Vec<(u32, [f32; 3])>,
    /// and those they destroyed
    #[serde(default)]
    gone: Vec<u32>,
    /// how many of each squad ever came
    #[serde(default)]
    squad_total: Option<HashMap<String, u32>>,
    /// and their vanish presets
    #[serde(default)]
    task_vanish: HashMap<String, u8>,
    /// the scripts' switches (and the wheel's and tutorials')
    #[serde(default)]
    switches: Option<(Switches, bool, bool)>,
    /// music boxes the scripts force or forbid (by spawner)
    #[serde(default)]
    music_box: HashMap<u32, bool>,
    /// properties the scripts set on spawners (`SeqAct_ModifyProperty`)
    #[serde(default)]
    spawn_props: HashMap<u32, Vec<(String, String)>>,
    /// physics joints the scripts destroyed
    #[serde(default)]
    joints_broken: Vec<String>,
    /// Tower orders remain pending while the world is stopped.
    #[serde(default)]
    tower_shots: Vec<(String, Vec3)>,
    #[serde(default)]
    tower_cmds: Vec<(Vec<Val>, u8, Vec<Val>)>,
    /// the tutorial lines up by op: shown at, gone at (none: until hidden)
    #[serde(default)]
    tutorials_up: Vec<(u32, f32, Option<f32>)>,
    #[serde(default)]
    tutorials_seen: Vec<u32>,
    /// objectives whose markers the journal turned the other way
    #[serde(default)]
    marker_flips: Vec<String>,
    /// the arms the scripts put on the player, and saving barred
    #[serde(default)]
    arms_mesh: Option<String>,
    #[serde(default)]
    saving_off: bool,
    /// the triggers used with something carried, on or off; the collision the scripts set
    #[serde(default)]
    item_triggers: HashMap<u32, bool>,
    #[serde(default)]
    collision: HashMap<u32, String>,
    /// who is on their way where the scripts sent them
    #[serde(default)]
    go_tos: Vec<(u32, Vec<u32>)>,
    /// how low each character may go, by the scripts; the scenes conversations wait on, those
    /// breaking off and those walked away from; pins pulled before their scene began; what is lit
    /// up; whether Corvo's hands are held
    #[serde(default)]
    min_health: HashMap<u32, f32>,
    #[serde(default)]
    conv_soiree: HashMap<u32, Vec<u32>>,
    #[serde(default)]
    conv_ending: Vec<u32>,
    #[serde(default)]
    walked_away: Vec<u32>,
    #[serde(default)]
    pins_pulled: HashMap<u32, Vec<String>>,
    #[serde(default)]
    highlights: Vec<u32>,
    #[serde(default)]
    input_off: bool,
    /// the dialogue branches' turns, and when the trees' timed nodes last led somewhere
    #[serde(default)]
    branches: Vec<(BranchKey, BranchState)>,
    #[serde(default)]
    node_time: Vec<((usize, u32), f32)>,
    /// the triggers attached to characters and to what scenes move
    #[serde(default)]
    touch_follow: HashMap<u32, (u32, Option<Vec3>)>,
    #[serde(default)]
    touch_ride: HashMap<u32, (u32, Option<Vec3>)>,
}

/// Whether a collision the scripts set (`ECollisionType`, Dishonored's) stops the player and the
/// characters: `BlockAll`, `BlockMovement` (for the player alone too), or the actor's own. Touching
/// ones, `BlockGameplay` (the old `BlockWeapons`) and `BlockNPCVision` let them through.
pub fn collision_blocks(ct: &str) -> bool {
    matches!(ct, "COLLIDE_BlockAll" | "COLLIDE_BlockMovement" | "COLLIDE_BlockMovement_PlayerOnly" | "COLLIDE_CustomDefault")
}

/// Corvo's view turned to something by the scripts (`DisSeqAct_PlayerTrackTarget`): over how long,
/// kept there till stopped or let go once there, how far he may look about it (degrees across, up
/// and down); how long it has been turning, and from where.
pub struct PlayerTrack {
    pub target: Vec<Val>,
    /// the bone of it looked at (`m_TrackedBone`)
    pub bone: Option<String>,
    pub blend: f32,
    pub hold: bool,
    pub free: [f32; 2],
    pub t: f32,
    pub from: Option<(f32, f32)>,
}

/// Corvo's things put away or given back.
#[derive(Clone, Debug, Default)]
pub struct InventoryOp {
    pub put_away: bool,
    /// his upgrades too (`m_bAlsoApplyToUpgrades`)
    pub upgrades: bool,
    /// what he keeps (`m_SkipTheseItems`, `m_SkipTheseAbstractItem`, `m_SkipTheseUpgrades`)
    pub keep: Vec<String>,
    /// his notes too (`m_bSkipAllChapterNotes`)
    pub keep_notes: bool,
}

/// Whom a line is said to: the actor saying it, the one it is said to (none: nobody named; none
/// within: Corvo), and how it looks at them (`eDisConvoLookType`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Address {
    by: u32,
    to: Option<Option<u32>>,
    look: u8,
}

/// What a conversation's speaker is doing that ends it (`DisConvoEndReasonEnum`: death,
/// behaviour change), or ends it unless it holds the speaker (`m_bIsBlocking` without
/// `m_bStopBlockingForAINotice`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Busy {
    Down,
    Fighting,
    Noticing,
}

/// A random or in-turn branch's state, by user (the speaker, or anyone for a global one), tree,
/// conversation (none for the tree's own nodes) and node or step.
type BranchKey = (u32, usize, usize, usize);

/// A loiter hook's watch (`DisConv_Hook_PlayerLoiter`): when it last looked, whether the
/// player was within its radius, and how long they have stayed of the time it rolled.
#[derive(Clone, Copy, Default)]
struct Loiter {
    last: f32,
    inside: bool,
    stayed: f32,
    time: f32,
}

impl Loiter {
    /// The player `d` metres off (on the ground plane): staying past the time rolled on
    /// entering fires the hook, and it rolls again. A pause of over half a second between
    /// looks counts as having left.
    fn update(&mut self, now: f32, d: f32, radius: f32, min: f32, max: f32) -> bool {
        let dt = now - self.last;
        let was = self.inside && dt <= 0.5;
        self.last = now;
        self.inside = d < radius;
        if self.inside && !was {
            self.time = min + rand::random::<f32>() * (max - min);
            self.stayed = 0.0;
        }
        if self.inside && was && self.time > 1e-4 {
            self.stayed += dt;
            if self.stayed > self.time {
                self.inside = false;
                return true;
            }
        }
        false
    }
}

/// An approach hook's output (`DisConv_Hook_Distance`), the player now `d` metres off and
/// `last` the distance last seen within the far edge: the close or the medium output as they
/// come within it, the far one as they come within that; beyond it nothing changes.
pub(crate) fn approach_band(last: &mut f32, d: f32, edges: [f32; 3], linked: [bool; 3]) -> Option<usize> {
    if d > edges[2] {
        return None;
    }
    let was = std::mem::replace(last, d);
    (0..2).find(|&i| linked[i] && d <= edges[i] && was > edges[i]).or((linked[2] && edges[2] < was).then_some(2))
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct BranchState {
    /// the last output picked at random (the first pick avoids output 0, as the original's
    /// does)
    last: usize,
    /// the turn, and a shuffled turn's order
    turn: u32,
    order: Vec<usize>,
}

/// A projectile the scripts fire: from and to where, what (its tweak, in small letters), how fast
/// (m/s) and for what damage.
#[derive(Clone, Debug)]
pub struct ScriptShot {
    pub from: Vec3,
    pub to: Vec3,
    pub what: String,
    pub speed: f32,
    pub damage: f32,
}

#[derive(Resource)]
pub struct Vm {
    pub g: Arc<Graph>,
    vals: Vec<Val>,
    st: Vec<OpState>,
    queue: VecDeque<(u32, u32)>,
    /// what the op being run reaches (`pump`)
    reached: Option<Vec<(u32, u32)>>,
    timers: Vec<(f32, u32, u32)>,
    latent: Vec<Latent>,
    remote: HashMap<String, Vec<u32>>,
    named: HashMap<String, Vec<u32>>,
    /// actor -> events it originates
    events_of: HashMap<u32, Vec<u32>>,
    /// a dialogue tree's path -> the outputs heard from whoever speaks it
    /// (`DisSeqEvent_DialogOutputs.m_pDialogTree`, with no dialogue actor its originator)
    tree_events: HashMap<String, Vec<u32>>,
    /// number of distinct inputs linked into each op (for AND gates)
    linked_inputs: Vec<u32>,
    pub effects: Vec<Effect>,
    flags: HashMap<String, bool>,
    /// active objectives (path) and task states (path)
    pub objectives: Vec<String>,
    pub tasks: HashMap<String, (TaskState, bool)>,
    /// where each task's marker points (`DisSeqAct_UpdateTaskTarget`): actor, label
    pub task_targets: HashMap<String, (u32, String)>,
    /// how a target's marker fades as Corvo nears (its `m_MarkerVanishPreset`,
    /// `EDisTaskMarkerVanishPreset`: 1 `DTTVP_VeryClose`, 2 `DTTVP_Never`; none: the marker's own)
    pub task_vanish: HashMap<String, u8>,
    pub travel: Option<String>,
    trace: bool,
    /// spawner index -> actor
    pub spawner_actor: HashMap<u32, u32>,
    pickup_actor: HashMap<u32, u32>,
    instance_actor: HashMap<u32, Vec<u32>>,
    /// trigger volumes of touch events: (actor, convex hulls)
    touch: Vec<(u32, Vec<Collider>)>,
    touching: HashSet<u32>,
    /// triggers the scripts attached to a character (`SeqAct_AttachToActor`): actor ->
    /// (its spawner, where the character was when it was attached, once known)
    pub touch_follow: HashMap<u32, (u32, Option<Vec3>)>,
    /// triggers attached to something a scene moves (trigger, what carries it and where that was
    /// then): they go with it
    pub touch_ride: HashMap<u32, (u32, Option<Vec3>)>,
    /// actors that are no characters the scripts moved (`SeqAct_Teleport`): where they are now
    pub moved: HashMap<u32, Vec3>,
    /// actors that are no characters the scripts destroyed (`SeqAct_Destroy`), gone for good
    gone: HashSet<u32>,
    /// a save's state (or a kept map's) was put back since the level started
    restored: bool,
    /// volumes that start colliding with nothing (`bCollideActors` false), by actor
    starts_off: HashSet<u32>,
    /// conversations being played: (speaker actor, dialogue tree, conversation, next step,
    /// time left)
    convs: Vec<(u32, usize, usize, usize, f32)>,
    /// dialogue trees by object path
    tree_by_path: HashMap<String, usize>,
    /// conversations played (object paths), random and in-turn branches' states, time
    /// limits' last passes
    fired_convs: HashSet<String>,
    branches: HashMap<BranchKey, BranchState>,
    node_time: HashMap<(usize, u32), f32>,
    /// what conversations' speakers are doing that their conversations mind; the
    /// conversations breaking off (their "Interrupted" way says its first line and ends) and
    /// those whose player has walked away once (by speaker)
    pub speaker_busy: HashMap<u32, Busy>,
    /// the speakers' story groups and those Corvo possesses; the group of what he possesses
    /// (a rat, a character), as the one setting hooks off
    pub speaker_group: HashMap<u32, String>,
    pub speaker_possessed: HashSet<u32>,
    /// the speakers whose brains suspect (the conversations' suspicion checks read it,
    /// `DisConv_CheckSpeakerSuspicionLevel`, 0x00CAB4B0)
    pub speaker_suspecting: HashSet<u32>,
    /// the speakers with a wall between them (`m_bMustHaveLOS`), and the slots of the trees that
    /// mind it (tree, slot)
    pub speakers_apart: HashSet<(u32, u32)>,
    sight_slots: Option<Vec<(usize, i32)>>,
    /// those whose conversation quiets all other talk (`m_bMakeOtherDialogQuiet`)
    pub quieting: HashSet<Entity>,
    pub player_group: Option<String>,
    conv_busy: HashMap<u32, (Option<Busy>, bool)>,
    conv_ending: HashSet<u32>,
    /// whom each conversation's line now is said to, by the conversation's owner
    addressed: HashMap<u32, Address>,
    /// a conversation's soiree playing (its actor -> the matinee ops), waited out before the
    /// conversation goes on (`DisConv_Soiree`)
    conv_soiree: HashMap<u32, Vec<u32>>,
    walked_away: HashSet<u32>,
    /// the player's view held by a conversation (`DisConv_PlayerLookAtSpeaker`, `_Actor`)
    pub conv_look: Option<ConvLook>,
    /// the conversations' labels passed, by who remembers them (a dialogue actor, the player
    /// `u32::MAX`), the conversation and the label (`DisConv_SeenDialogLabel`)
    labels: HashSet<(u32, String, String)>,
    /// the kinds of thing Corvo holds (`DisConv_HasInventoryItemEquipped`: class names)
    pub equipped: Vec<String>,
    /// the speaking characters' pawn tweaks, their own first then those they derive from
    /// (`DisConv_SpeakerHasTweaks`)
    pub speaker_tweaks: HashMap<u32, Vec<String>>,
    /// how each speaking character stands to a fight (`DisConv_SpeakerCombatStatus`) and its
    /// faction (`DisConv_FactionBranch`)
    pub speaker_status: HashMap<u32, u8>,
    pub speaker_faction: HashMap<u32, String>,
    /// how each speaking character takes Corvo (`EDisConvRelationship`: 0 ally, 1 neutral, 2
    /// enemy)
    pub speaker_relation: HashMap<u32, u8>,
    /// what the player has, by thing and by class (`DisConv_HasInventoryItem`)
    pub owned: Vec<String>,
    /// speakers and the tree they answer with (for the player approaching / loitering),
    /// their positions, and their approach and loiter hooks' watch (by speaker and node)
    speaker_tree: HashMap<u32, usize>,
    /// the level's own tree for a character (its spawner's `m_pDialogVoiceData`), asked before
    /// its everyday voice's
    level_tree: HashMap<u32, usize>,
    /// who a conversation is had with, by its speaker: the character who set it off
    conv_partner: HashMap<u32, u32>,
    /// the voices a character speaks with (the level's own for it, its everyday one), and every
    /// voice's own recordings (`BarkVoice::own`)
    speaker_voices: HashMap<u32, [Option<u32>; 2]>,
    recordings: Arc<Vec<std::collections::BTreeMap<String, String>>>,
    pub speaker_pos: HashMap<u32, Vec3>,
    pub player_pos: Option<Vec3>,
    /// the player's eye and the way he looks (for the look-at hooks)
    pub player_view: Option<(Vec3, Vec3)>,
    /// a look-at hook's watch (by speaker and node): the target looked at, since when, fired
    hook_look: HashMap<(u32, u32), (usize, f32, bool)>,
    hook_dist: HashMap<(u32, u32), f32>,
    hook_loiter: HashMap<(u32, u32), Loiter>,
    /// NPC states last frame (for death / alert events)
    npc_seen: HashMap<Entity, (Mode, Alert, f32, bool)>,
    /// how many of Corvo's noises each character had heard (`DisSeqEvent_PlayerHeard`)
    npc_heard: HashMap<Entity, u32>,
    /// characters who have come on a body (for `DisSeqEvent_CorpseDetected`)
    npc_saw_body: HashSet<Entity>,
    /// each character's attention level as last seen (its steps fire the attention events)
    npc_attn: HashMap<Entity, u8>,
    /// those being assassinated (`DisSeqEvent_Assassinated` started for them), and whether
    /// it has finished them
    being_assassinated: HashMap<Entity, bool>,
    /// someone hostile is fighting Corvo (an autosave waits for peace: `DIAT_PlayerInCombat`)
    in_combat: bool,
    /// Corvo's health and mana, and the characters' health by their spawner (`SeqAct_GetProperty`)
    readings: (f32, f32, HashMap<u32, f32>),
    /// Corvo is in a rat
    in_rat: bool,
    /// the actors whose destruction the scripts were told of (`SeqEvent_Destroyed`)
    destroyed: HashSet<u32>,
    /// river krusts whose pearl was taken (by actor)
    looted: HashSet<u32>,
    player_combat: bool,
    player_crouch: bool,
    pub time: f32,
    /// matinee positions kept between plays (movers stay where they stopped)
    interp_pos: HashMap<u32, f32>,
    /// the campaign's scripts merged in: their first op and variable
    pub campaign: Option<(u32, u32)>,
    /// the campaign's chaos level (`DisSeqVar_DarknessLevel`), its score (`DisSeqVar_Darkness`)
    /// and the score's steps (`m_DarknessLevels`), kept from the player's statistics
    pub darkness: i32,
    pub darkness_score: i32,
    /// the Trials' run's score (`DisSeqVar_DLC05_Score`)
    pub challenge_score: i64,
    pub darkness_levels: Vec<i32>,
    /// `SeqAct_PrepareMapChange`'s map
    pending_map: Option<String>,
    pending_levels: Vec<String>,
    /// ops of streamed sublevels that aren't loaded: (first, end, level name)
    inert: Vec<(u32, u32, String)>,
    /// each package's ops and whether the scripts stream it
    level_ops: Vec<(String, bool, u32, u32)>,
    /// what the campaign scripts asked for
    pub campaign_fx: Vec<crate::campaign::CampaignFx>,
    /// a travel destination in no map here: travel there unless the campaign changes map
    pub goto_fallback: Option<(String, f32)>,
    /// rat spawners the scripts started (`DisSeqAct_ActivateRatSpawner`)
    pub rat_spawns: Vec<u32>,
    /// launchers the scripts fire (`DisSeqAct_ActivateProjectileLauncher`): `scene.traps`
    pub launches: Vec<u32>,
    /// what the scripts do to the characters and the world (`script_world`)
    pub ai_fx: Vec<crate::script_world::AiFx>,
    /// the spawner of the character Corvo possesses
    pub possessed: Option<u32>,
    /// usable objects the scripts move (`DisSeqAct_ActivateUsable`): actor, the stage it is to be
    /// left at (else the next), and whether it goes round to it when there already
    pub usable_stages: Vec<(u32, Option<i32>, bool)>,
    /// taps to run (`water`), by actor
    pub taps: Vec<u32>,
    /// those the scripts sent somewhere who are still on their way (`DisSeqAct_AIGoToActor`'s op,
    /// their spawners)
    go_tos: HashMap<u32, Vec<u32>>,
    /// river krusts told to spit at something (`DisSeqAct_RiverKrustSpitAtTarget`): krust, where
    pub krust_spits: Vec<(u32, Vec3)>,
    /// Bend Time's desaturation as the trials set it (`DisSeqAct_DLC05_SetBendTimeDesaturation`:
    /// the Oil Rain trial's 0.2), and stuck bolts to be cleared (`DisSeqAct_DLC05_RemoveArrows`)
    pub bend_desaturation: Option<f32>,
    pub remove_arrows: bool,
    /// screen effects the scripts started (`DisSeqAct_PostProcess` `m_Effect`: "Epp_Knocked",
    /// "Epp_Weepers"...), for the post-process graph (`ppgraph`)
    pub post_effects: Vec<String>,
    /// until when (the scripts' clock) the last knock (`Epp_Knocked`) lasts
    pub knocked_until: f32,
    /// watch towers told to fire at something (`DisSeqAct_WatchTowerShootAtTarget`): the
    /// tower (actor name), where
    pub tower_shots: Vec<(String, Vec3)>,
    /// actors the scripts highlight (`DisSeqAct_Highlight`: the golden rim, `highlight`)
    pub highlights: HashSet<u32>,
    /// the light range the scripts set for Corvo's visibility (`DisSeqAct_SetPlayerVisSettings`;
    /// darkest, brightest), till they clear it
    pub player_vis: Option<[f32; 2]>,

    /// characters whose awareness of Corvo shows though they're no enemy
    /// (`DisSeqAct_OverrideAwarenessDisplay`: Emily seeking him at hide-and-seek)
    pub awareness_shown: HashSet<u32>,
    /// the journal the scripts open, on a tab (`DisSeqAct_OpenJournal` `m_Tab`)
    pub open_journal: Option<String>,
    /// Corvo's things put away (`DisSeqAct_BackupAndClearInventory`) and given back
    /// (`DisSeqAct_RestoreInventoryFromBackup`)
    pub inventory_ops: Vec<InventoryOp>,
    /// whether his things are put away now (kept in step with his stash each frame)
    pub has_stash: bool,
    /// the journal closes seen, and Corvo's mana last frame (for their events)
    journal_viewed: u32,
    mana_was: Option<f32>,
    /// `DisSeqEvent_TaskActivated` ops that fired (their objective came up)
    task_events: HashSet<u32>,
    rat_bites: u32,
    /// objectives plus active tasks last seen (`DisSeqEvent_TaskActivated` looks again on a change)
    active_count: usize,
    /// where each spawner's character stands (for `SeqAct_GetDistance`), and whether it walks
    /// a patrol or else where it keeps its post (whose behaviour a nav point reached is)
    pub npc_pos: HashMap<u32, Vec3>,
    /// the health of each character by its spawner, this frame's script damage taken off (none
    /// left: it takes no more, and its damage events hear no more)
    pub npc_health: HashMap<u32, f32>,
    /// how low each character may go (`DisSeqAct_LimitPawnMinHealth`), as of the ops run
    min_health: HashMap<u32, f32>,
    npc_duty: HashMap<u32, Option<Vec3>>,
    /// the character possessed last frame (`DisSeqEvent_Possessed` Started / Finished)
    possessed_was: Option<u32>,
    /// nav points with `DisSeqEvent_PatrolPointReached` (actor, where) and the characters at
    /// them now (actor, spawner)
    patrol_points: Option<Vec<(u32, Vec3)>>,
    at_points: HashSet<(u32, u32)>,
    /// `SeqEvent_LOS` ops Corvo is looking at
    looking: HashSet<u32>,
    /// usable objects the scripts lock (true) or unlock (`DisSeqAct_Lock`): actor
    pub usable_locks: Vec<(u32, bool)>,
    /// the scripts' own usable objects (nothing to animate: transition doors) locked now
    scripted_locked: HashSet<u32>,
    /// usable objects the scripts turned off (`SeqAct_Toggle`'s Turn Off: `DishonoredUsableObject.OnToggle`): not to be used till turned on
    pub usables_off: HashSet<u32>,
    /// material parameters set (`SeqAct_SetMatInstScalarParam`): material instance path,
    /// parameter, value
    pub mat_params: Vec<(String, String, f32)>,
    /// materials put on things (`SeqAct_SetMaterial`): targets, scene material
    pub set_materials: Vec<(Vec<Val>, u32)>,
    /// `SeqAct_Timer`s running: when each started
    timer_start: HashMap<u32, f32>,
    /// Corvo's abstract items by `Group.Name` (`DisSeqAct_GetAbstractItemQuantity`), kept up
    /// to date by the world
    pub item_counts: HashMap<String, u32>,
    /// Corvo's (Daud's) upgrades, as the world has them
    pub player_upgrades: Vec<String>,
    /// the player's controls switched off by the scripts (SeqAct_ToggleInput)
    pub input_off: bool,
    /// characters Pull can't take (DisDLC07SeqAct_SetPullOverride: Lizzy Stride), by spawner
    pub pull_blocked: HashSet<u32>,
    /// Pull's character pulls begun (0) and over (1), for DisDLC07SeqEvent_NPCPulled's outputs
    pub npc_pulled: Vec<usize>,
    /// Wwise states the scripts set (`SeqAct_AkSetState`: group, state), for the audio to take
    pub wwise_states: Vec<(String, String)>,
    /// characters the scripts let Daud plant something on (`DisDLC06SeqAct_NPCAddPutPocketInteraction`:
    /// Timsh, the forged document): (spawner, its words); and those he planted it on, by actor
    pub put_pockets: Vec<(u32, String)>,
    pub put_pocketed: Vec<u32>,
    /// jolts to the view the scripts give (`DisSeqAct_CameraShake`: the Slaughterhouse's
    /// machines, uu/s)
    shakes: Vec<f32>,
    /// saving barred by the scripts (`DisDLC07SeqAct_ToggleSaving`: the Brigmore intro's dream)
    pub saving_off: bool,
    /// the tutorial lines on screen cleared (`DisDLC07SeqAct_ClearTutorials`)
    pub clear_tutorials: bool,
    /// The Knife of Dunwall ended: Daud as he is kept for The Brigmore Witches (high chaos?)
    pub transition_out: Option<bool>,
    /// The Brigmore Witches took Daud up from it: his state to put in place
    pub transition_in: Option<Box<crate::gameplay::PlayerStats>>,
    /// the arms the scripts put on the player (`DisDLC07SeqAct_SetPlayerArmsMesh`: a mesh path)
    pub arms_mesh: Option<String>,
    /// characters' heads changed for another of their type's (`DisDLC06SeqAct_NPCSetHeadMesh`:
    /// Billie Lurk's), by spawner: the head's index
    pub head_meshes: Vec<(u32, usize)>,
    /// traces the scripts ask for (`SeqAct_Trace`: the world between two things, the void's
    /// Delilah in Daud's sight): (op, from, to), answered next frame (`trace_done`)
    pub traces: Vec<(u32, Vec3, Vec3)>,
    /// volumes (`scene.volumes`) whose placed mines the scripts destroy
    /// (`DisDLC06SeqAct_DestroyArcMines`: a scene's ground cleared before it plays)
    pub destroy_mines: Vec<u32>,
    /// the triggers used with something carried that the scripts have on (`DisTriggerAbstractItem`'s
    /// `m_bEnabled`, then `SeqAct_Toggle`): by actor
    pub item_triggers: HashMap<u32, bool>,
    /// what `SeqAct_ChangeCollision` set on actors (`COLLIDE_*`): kept in saves and put back,
    /// and read by the physics volumes that start colliding with nothing
    pub collision: HashMap<u32, String>,
    /// sections' pins pulled before their scene plays, by its op (`SCT_<pin>`)
    pins_pulled: HashMap<u32, Vec<String>>,
    /// what each character (by its actor) would be at, scenes aside, this frame: a scene holding
    /// it in a lower slot of its brain's breaks off (`Interrupted`)
    pub calls: HashMap<u32, Call>,
    /// scenes waiting at a place for one of their characters to get where it walks
    /// (`WaitForGoalReached`), by their ops
    pub holds: HashMap<u32, f32>,
    /// how far each character (spawner) at a distractor is into its scene: the scripts' own
    /// playing of it (its props, its effects, its sounds: `ESAP_Distractor`) keeps to that, loop
    /// for loop
    pub leads: HashMap<u32, f32>,
    /// how many of each squad ever came (`npc::SpawnQueue`'s, for saves), and as a save had them
    pub squad_total: HashMap<String, u32>,
    pub squads_back: Option<HashMap<String, u32>>,
    /// the game to end in so long (s), with these words (`plot`)
    pub ending: Option<(f32, String)>,
    /// a story pack's end reached (DisDLC06SeqAct_EndDLC06, DisDLC07SeqAct_EndDLC07): its
    /// credits over, back to the main menu
    pub story_end: bool,
    /// the scripts stop Corvo's active power (`DisSeqAct_CancelPlayerActivePower`)
    pub cancel_powers: Vec<String>,
    /// scripted bent time (`DisSeqAct_BendTime`): the world's dilation, or the end of it
    /// (none: ended), over how long
    pub bend_time: Vec<(Option<(f32, f32, bool)>, f32)>,
    /// characters to vanish once out of sight (`DisSeqAct_NPCMarkForVanish`): targets, op,
    /// marked (else cancelled)
    pub vanish: Vec<(Vec<Val>, u32, bool)>,
    /// Corvo's view held on something (`DisSeqAct_PlayerTrackTarget`): target, blend time
    pub player_track: Option<PlayerTrack>,
    /// pickups hung on characters (`DisSeqAct_AttachPickup`): targets, pickups, attach (else
    /// detach)
    pub attach_pickups: Vec<(Vec<Val>, Vec<Val>, bool)>,
    /// Corvo is inside a creature (the possession proxy)
    player_proxy: bool,
    /// a Blink is moving Corvo
    blinking: bool,
    /// characters standing in trigger volumes (volume actor, spawner)
    npc_touching: HashSet<(u32, u32)>,
    /// the spawners whose characters are down (bodies set off only what lets them)
    down_spawners: HashSet<u32>,
    /// volumes whose touch events characters can set off (`bPlayerOnly` false)
    npc_touch_actors: Option<Vec<u32>>,
    /// Corvo's health / mana set (`DisSeqAct_SetPlayerHealth` / `Mana`): percent of the most
    pub vitals: Vec<(Option<f32>, Option<f32>)>,
    /// elixirs given or taken (`DisSeqAct_ModifyElixirCount`): mana (else health), how many,
    /// and whether so many is all he has
    pub elixirs: Vec<(bool, i32, bool)>,
    /// upgrades given (`DisSeqAct_GiveUpgrade`: tweak names) and keys taken (`DisSeqAct_RemoveKey`)
    pub upgrades: Vec<String>,
    pub keys_taken: Vec<String>,
    /// Corvo's ammunition changed (`DisSeqAct_ModifyAmmo`): add (0), set (1) or remove (2),
    /// and (type, amount)
    pub ammo_mods: Vec<(u8, Vec<(u8, i32)>)>,
    /// the quick-access wheel shut (`DisSeqAct_TogglePowerWheel`)
    pub wheel_off: bool,
    /// the tutorial lines up (`DisSeqAct_SetTutorialMessage`, by op): when shown, until when
    tutorials_up: HashMap<u32, (f32, f32)>,
    /// the hints to be shown once that have been (`m_bShowOnce`)
    tutorials_seen: HashSet<u32>,
    /// objectives whose markers the journal turned the other way (`OnToggleHUDMarker`)
    marker_flips: std::collections::BTreeSet<String>,
    /// characters dressed differently (`DisSeqAct_NPCSetMaterials`): targets, op, set (else
    /// back to their own)
    pub npc_materials: Vec<(Vec<Val>, u32, bool)>,
    /// projectiles the scripts fire (`DisSeqAct_FireProjectile`)
    pub projectiles: Vec<ScriptShot>,
    /// blasts the scripts set off (`DisSeqAct_TriggerExplosion`): where, and the op (its
    /// cooked blast)
    pub explosions: Vec<(Vec3, u32)>,
    /// the speaker whose tree is being walked (its dialogue outputs)
    walk_speaker: Option<u32>,
    /// the walk came to a `DisConv_TryFallbackTree`: the speaker's next tree is asked
    walk_fallback: bool,
    /// characters speaking for a one-shot dialogue actor (`DisSeqAct_DialogInputs` Target with a
    /// DialogOneShot): talking to the character uses the one-shot's tree (the Empress)
    pawn_oneshot: HashMap<u32, u32>,
    /// doors open (their actors): swung clockwise (`DisSeqCond_IsDoorOpen`)
    door_open: HashMap<u32, bool>,
    /// characters' pawn tweaks by spawner (`DisSeqCond_CompareTweaks`)
    pub npc_pawn: HashMap<u32, String>,
    /// physics set on things (`SeqAct_SetPhysics`): targets, `newPhysics`
    pub set_physics: Vec<(Vec<Val>, String)>,
    /// possession put on characters (`DisSeqAct_OverridePossess`): targets, the op (else
    /// cleared), where Corvo comes out
    pub possess_overrides: Vec<(Vec<Val>, Option<u32>, Option<Vec3>)>,
    /// the rain box set (`DisSeqAct_SetRainEmitter`): op, emitter, drops, start delay
    pub rain: Option<(u32, Vec<Val>, u32, f32)>,
    /// items put in Corvo's hands (`DisSeqAct_EquipItemType`): targets, item class
    /// (who, what, in the left hand, at once: no clip)
    pub equip: Vec<(Vec<Val>, String, bool, bool)>,
    /// how long the scripts' lens effects take to come up and to go (s), by op
    pub lens_fades: HashMap<u32, [f32; 2]>,
    /// camera lens effects (`DisSeqAct_SpawnCameraLensEffect`): op, and to start (particle
    /// system, looping, life span) or else stop looping
    pub lens: Vec<(u32, Option<(u32, bool, f32)>)>,
    /// the Drop Attack trial's fall effect started or stopped (`DisSeqAct_DLC05_FallSpeedFX`), by op
    pub fall_fx: Vec<(u32, bool)>,
    /// the scripts' switches over Corvo's means
    pub switches: Switches,
    /// limbs the scripts cut (`DisSeqAct_SeverLimb`): targets, the joint, whether eaten (no piece left)
    pub severs: Vec<(Vec<Val>, String, bool, bool)>,
    /// music boxes the scripts force (true) or forbid (false), by spawner
    /// (`DisSeqAct_PlayMusicBox`; absent: as the Overseer wishes)
    pub music_box: HashMap<u32, bool>,
    /// properties the scripts set on spawners before they spawn (`SeqAct_ModifyProperty`:
    /// `m_bAwareOfPlayerUponStartup`), by spawner
    pub spawn_props: HashMap<u32, Vec<(String, String)>>,
    /// bone charm effects the scripts give the charms their factories make
    /// (`DisSeqAct_SetBoneCharmEffect`): where the charm stands, the effect's id
    pub charm_effects: Vec<(Vec3, i32)>,
    /// watch towers the scripts work (`DisSeqAct_WatchTower`): targets, the input (off, on,
    /// toggle, explore, alert, switch polarity), what to track
    pub tower_cmds: Vec<(Vec<Val>, u8, Vec<Val>)>,
    /// who the scripts hold to have done the damage to things (`SeqAct_SetDamageInstigator`)
    pub instigators: HashMap<u32, Val>,
    /// Corvo's statistics by the original's names (`ePlayerStat_*`), kept up to date by the
    /// world (`DisSeqAct_GetPlayerStat`), and those the scripts reset
    pub stat_values: HashMap<String, u32>,
    pub stat_resets: Vec<String>,
    /// velocities the scripts give things (`SeqAct_SetVelocity`): the actor, m/s
    pub velocities: Vec<(u32, Vec3)>,
    /// placed particle systems' actors (`scene.particles` -> actor)
    particle_actor: HashMap<u32, u32>,
    /// characters the scripts draw in the foreground group (`DisSeqAct_OutsiderConfig`: the
    /// Outsider, never cut by the walls about him), by spawner
    pub foreground: Vec<u32>,
    /// the map's state to keep for a return to it (`DisSeqAct_SaveLevelState`): partial
    pub level_state_save: Option<bool>,
    /// levels whose kept state the scripts drop (`DisSeqAct_DiscardLevelState`; "*": all,
    /// `DisSeqAct_DiscardAllLevelStates`)
    pub level_state_discards: Vec<String>,
    /// forbidden zones' factions set (or cleared) by the scripts
    /// (`DisSeqAct_ForbiddenZoneOverride`): zones, owners, forbidden, set
    pub zone_overrides: Vec<(Vec<Val>, Vec<Val>, Vec<Val>, bool)>,
    /// forbidden zones the scripts switch on or off (`SeqAct_Toggle`)
    pub zone_toggles: Vec<(Val, bool)>,
    /// characters told to protect the neutral or not (`DisSeqAct_AIProtectNeutralsOverride`)
    pub protect_overrides: Vec<(Vec<Val>, Option<bool>)>,
    /// characters' flags: 0 ignoring physics' blows (`DisSeqAct_NPCIgnoreRBDamages`), 1 no
    /// teleport back onto the navmesh (`DisSeqAct_NPCDisableTeleportOnNavmesh`)
    pub npc_flags: Vec<(Vec<Val>, u8, bool)>,
    /// ambushes (`DisSeqAct_AIAmbush`): who, at which point, start (else stop)
    pub ambush_cmds: Vec<(Vec<Val>, Vec<Val>, bool)>,
    /// the damage each `SeqEvent_TakeDamage` has taken towards its threshold
    damage_acc: HashMap<u32, f32>,
    /// physics joints the scripts destroyed (`SeqAct_Destroy` on an `RB_ConstraintActor`):
    /// what hung by them falls
    pub joints_broken: std::collections::HashSet<String>,
    /// damage the scripts deal to things (`SeqAct_ModifyHealth` on a prop): its instances, how much
    pub prop_damage: Vec<(Vec<u32>, f32)>,
    /// doorways the scripts muffle (`DisSeqAct_SetAudioOcclusion`): their names, for Corvo, for
    /// the AI
    pub portal_occlusion: Vec<(Vec<String>, f32, f32)>,
    /// whale oil tanks the scripts fill (`DisSeqAct_RefillWhaleOilBattery`): their instances,
    /// to what percentage
    pub tank_refills: Vec<(Vec<u32>, f32)>,
    /// Dunwall City Trials: what the scripts ask of the challenge (`challenge.rs`), whether it
    /// is in expert mode, whether this map's clockwork doll was found before
    pub challenge_fx: Vec<crate::challenge::ChallengeFx>,
    pub expert: bool,
    pub doll_found: bool,
    /// what was given since an unlock was last shown
    grants: Vec<crate::challenge::Grant>,
    /// the factories' whale oil tanks made (Oil Drop): the tank's actor, where, its turn (a
    /// UE rotator); each pool's next (by its first actor)
    pub tank_spawns: Vec<(u32, Vec3, [i32; 3])>,
    pool_next: HashMap<u32, usize>,
    /// the thief's watch for being seen (`DisSeqAct_DLC05_PlayerBusted`: its op, while on);
    /// the actors the challenge marks (`DisSeqAct_DLC05_MarkerControl`); the ammunition by
    /// `eDisAmmoType` (count, capacity: `DisSeqAct_DLC05_GetAmmoInfo`)
    pub busted: Option<u32>,
    pub dlc_markers: std::collections::BTreeSet<u32>,
    pub ammo: [(u32, u32); 8],
    /// the last blow each character took, by its actor (`DisSeqAct_DLC05_GetDeathInfo`): its damage
    /// type, whether Corvo dealt it, whether by his own hand (his blade, a choke: the damage's
    /// causer his pawn, not a missile)
    pub last_blow: std::collections::HashMap<u32, (String, bool, bool)>,
    /// movers' navigation meshes the scripts join to the rest (true) or part from it
    /// (`ArkSeqAct_ChangePylonConnection`): the pylon's actor
    pub pylon_links: Vec<(String, bool)>,
    /// physics bursts the scripts set off (`RB_RadialImpulseActor` toggled): where, its
    /// impulse (reach, strength, speed change, falloff)
    pub impulses: Vec<(Vec3, [f32; 4])>,
    /// the scripts' pushes along a line (`RB_LineImpulseActor`): from where, and its way, reach,
    /// strength, speed set outright, first thing only
    pub line_impulses: Vec<(Vec3, [f32; 7])>,
    /// the trials' shortcuts (`DisSeqAct_DLC05_SetPowerWheelShortcuts`): the keyboard's ten, the pad's four
    pub wheel_shortcuts: Vec<([Option<String>; 10], [Option<String>; 4])>,
    /// achievements the scripts judge (`DisSeqAct_EvalAchievement`), and whether the mission's
    /// statistics reset after (`m_bResetStats`)
    pub achievement_evals: Vec<(String, bool)>,
    /// the sounds factories made (`ActorFactoryAkAmbientSound`), by the actor standing for
    /// them (its spawn point), and the emitters made for them
    factory_sounds: HashMap<u32, String>,
    factory_ambients: HashMap<u32, usize>,
    /// characters struck by a typed blow lately (when): their health's drop was that blow
    pub recent_hits: HashMap<Entity, f32>,
    /// characters the scripts hurt lately (`SeqAct_ModifyHealth`, when): their damage events
    /// were told as it was dealt
    scripted_hurt: HashMap<u32, f32>,
}

impl Vm {
    pub(crate) fn new(g: Arc<Graph>, scene_volumes: &[dhcook::format::Volume]) -> Vm {
        let n_ops = g.ops.len();
        let mut vm = Vm {
            vals: g.vars.iter().map(initial_value).collect(),
            st: vec![OpState::default(); n_ops],
            queue: VecDeque::new(),
            reached: None,
            timers: Vec::new(),
            latent: Vec::new(),
            remote: HashMap::new(),
            named: HashMap::new(),
            events_of: HashMap::new(),
            tree_events: HashMap::new(),
            linked_inputs: vec![0; n_ops],
            effects: Vec::new(),
            flags: HashMap::new(),
            objectives: Vec::new(),
            tasks: HashMap::new(),
            task_targets: HashMap::new(),
            task_vanish: HashMap::new(),
            travel: None,
            trace: std::env::var("DH_KISMET_TRACE").is_ok(),
            spawner_actor: HashMap::new(),
            pickup_actor: HashMap::new(),
            instance_actor: HashMap::new(),
            touch: Vec::new(),
            touching: HashSet::new(),
            touch_follow: HashMap::new(),
            touch_ride: HashMap::new(),
            moved: HashMap::new(),
            gone: HashSet::new(),
            restored: false,
            starts_off: HashSet::new(),
            convs: Vec::new(),
            tree_by_path: g.dialog_trees.iter().enumerate().map(|(i, t)| (t.path.clone(), i)).collect(),
            fired_convs: HashSet::new(),
            branches: HashMap::new(),
            node_time: HashMap::new(),
            speaker_busy: HashMap::new(),
            speaker_group: HashMap::new(),
            speaker_possessed: HashSet::new(),
            speaker_suspecting: HashSet::new(),
            speakers_apart: HashSet::new(),
            sight_slots: None,
            quieting: HashSet::new(),
            player_group: None,
            conv_busy: HashMap::new(),
            conv_ending: HashSet::new(),
            addressed: HashMap::new(),
            conv_soiree: HashMap::new(),
            walked_away: HashSet::new(),
            conv_look: None,
            labels: HashSet::new(),
            equipped: Vec::new(),
            speaker_tweaks: HashMap::new(),
            speaker_status: HashMap::new(),
            speaker_faction: HashMap::new(),
            speaker_relation: HashMap::new(),
            owned: Vec::new(),
            // one-shot dialogue actors answer from where they stand
            speaker_tree: g.dialogs.iter().map(|d| (d.actor, d.tree as usize)).collect(),
            level_tree: HashMap::new(),
            conv_partner: HashMap::new(),
            speaker_voices: HashMap::new(),
            recordings: Arc::default(),
            speaker_pos: g.dialogs.iter().filter_map(|d| g.actors.get(d.actor as usize).map(|a| (d.actor, Vec3::from(a.position)))).collect(),
            player_pos: None,
            hook_dist: HashMap::new(),
            hook_loiter: HashMap::new(),
            player_view: None,
            hook_look: HashMap::new(),
            npc_seen: HashMap::new(),
            npc_heard: HashMap::new(),
            npc_saw_body: HashSet::new(),
            npc_attn: HashMap::new(),
            being_assassinated: HashMap::new(),
            in_combat: false,
            readings: (0.0, 0.0, HashMap::new()),
            in_rat: false,
            destroyed: HashSet::new(),
            looted: HashSet::new(),
            player_combat: false,
            player_crouch: false,
            time: 0.0,
            interp_pos: HashMap::new(),
            campaign: None,
            darkness: 0,
            darkness_score: 0,
            challenge_score: 0,
            darkness_levels: Vec::new(),
            pending_map: None,
            pending_levels: Vec::new(),
            inert: Vec::new(),
            level_ops: Vec::new(),
            campaign_fx: Vec::new(),
            goto_fallback: None,
            rat_spawns: Vec::new(),
            launches: Vec::new(),
            ai_fx: Vec::new(),
            possessed: None,
            usable_stages: Vec::new(),
            taps: Vec::new(),
            go_tos: HashMap::new(),
            krust_spits: Vec::new(),
            post_effects: Vec::new(),
            bend_desaturation: None,
            remove_arrows: false,
            knocked_until: 0.0,
            tower_shots: Vec::new(),
            highlights: HashSet::new(),
            player_vis: None,

            awareness_shown: HashSet::new(),
            open_journal: None,
            inventory_ops: Vec::new(),
            has_stash: false,
            journal_viewed: 0,
            mana_was: None,
            task_events: HashSet::new(),
            rat_bites: 0,
            active_count: 0,
            npc_pos: HashMap::new(),
            npc_health: HashMap::new(),
            min_health: HashMap::new(),
            npc_duty: HashMap::new(),
            possessed_was: None,
            patrol_points: None,
            at_points: HashSet::new(),
            looking: HashSet::new(),
            usable_locks: Vec::new(),
            scripted_locked: HashSet::new(),
            usables_off: HashSet::new(),
            mat_params: Vec::new(),
            set_materials: Vec::new(),
            timer_start: HashMap::new(),
            item_counts: HashMap::new(),
            player_upgrades: Vec::new(),
            input_off: false,
            pull_blocked: HashSet::new(),
            npc_pulled: Vec::new(),
            wwise_states: Vec::new(),
            put_pockets: Vec::new(),
            put_pocketed: Vec::new(),
            shakes: Vec::new(),
            saving_off: false,
            clear_tutorials: false,
            transition_out: None,
            transition_in: None,
            arms_mesh: None,
            head_meshes: Vec::new(),
            traces: Vec::new(),
            destroy_mines: Vec::new(),
            item_triggers: g.actors.iter().enumerate().filter_map(|(i, a)| a.item_trigger.as_ref().map(|t| (i as u32, t.enabled))).collect(),
            collision: HashMap::new(),
            pins_pulled: HashMap::new(),
            calls: HashMap::new(),
            holds: HashMap::new(),
            leads: HashMap::new(),
            squad_total: HashMap::new(),
            squads_back: None,
            ending: None,
            story_end: false,
            cancel_powers: Vec::new(),
            bend_time: Vec::new(),
            vanish: Vec::new(),
            player_track: None,
            lens: Vec::new(),
            lens_fades: HashMap::new(),
            fall_fx: Vec::new(),
            equip: Vec::new(),
            rain: None,
            possess_overrides: Vec::new(),
            set_physics: Vec::new(),
            player_proxy: false,
            blinking: false,
            npc_touching: HashSet::new(),
            down_spawners: HashSet::new(),
            npc_touch_actors: None,
            npc_pawn: HashMap::new(),
            door_open: HashMap::new(),
            // the characters answering for one-shot dialogue actors, from the scripts' links
            walk_speaker: None,
            walk_fallback: false,
            pawn_oneshot: {
                let mut m = HashMap::new();
                let actor_of = |v: &u32| match g.vars.get(*v as usize).and_then(|v| v.props.get("ObjValue")) {
                    Some(KVal::Actor(a)) => Some(*a),
                    _ => None,
                };
                // (and the characters a one-shot's speakers are attached to)
                for d in &g.dialogs {
                    for p in d.me.iter().chain(d.others.iter().flatten()) {
                        m.insert(*p, d.actor);
                    }
                }
                for op in g.ops.iter().filter(|o| o.class == "DisSeqAct_DialogInputs" && !o.props.contains_key("m_pDialogTree")) {
                    let shots: Vec<u32> = op.vars.iter().filter(|l| l.desc == "DialogOneShot").flat_map(|l| l.vars.iter()).filter_map(actor_of).collect();
                    for p in op.vars.iter().filter(|l| l.desc == "Target").flat_map(|l| l.vars.iter()).filter_map(actor_of) {
                        if let Some(o) = shots.first() {
                            m.insert(p, *o);
                        }
                    }
                }
                m
            },
            vitals: Vec::new(),
            elixirs: Vec::new(),
            upgrades: Vec::new(),
            keys_taken: Vec::new(),
            ammo_mods: Vec::new(),
            wheel_off: false,
            tutorials_up: HashMap::new(),
            tutorials_seen: HashSet::new(),
            marker_flips: Default::default(),
            switches: Switches::default(),
            severs: Vec::new(),
            music_box: HashMap::new(),
            spawn_props: HashMap::new(),
            charm_effects: Vec::new(),
            tower_cmds: Vec::new(),
            instigators: HashMap::new(),
            stat_values: HashMap::new(),
            stat_resets: Vec::new(),
            velocities: Vec::new(),
            particle_actor: HashMap::new(),
            foreground: Vec::new(),
            level_state_save: None,
            level_state_discards: Vec::new(),
            zone_overrides: Vec::new(),
            zone_toggles: Vec::new(),
            protect_overrides: Vec::new(),
            npc_flags: Vec::new(),
            ambush_cmds: Vec::new(),
            damage_acc: HashMap::new(),
            joints_broken: Default::default(),
            prop_damage: Vec::new(),
            portal_occlusion: Vec::new(),
            tank_refills: Vec::new(),
            challenge_fx: Vec::new(),
            expert: false,
            doll_found: false,
            grants: Vec::new(),
            tank_spawns: Vec::new(),
            pool_next: HashMap::new(),
            busted: None,
            dlc_markers: Default::default(),
            ammo: [(0, 0); 8],
            last_blow: Default::default(),
            pylon_links: Vec::new(),
            impulses: Vec::new(),
            line_impulses: Vec::new(),
            wheel_shortcuts: Vec::new(),
            achievement_evals: Vec::new(),
            factory_sounds: HashMap::new(),
            factory_ambients: HashMap::new(),
            recent_hits: HashMap::new(),
            scripted_hurt: HashMap::new(),
            explosions: Vec::new(),
            projectiles: Vec::new(),
            npc_materials: Vec::new(),
            attach_pickups: Vec::new(),
            g: g.clone(),
        };
        for (i, op) in g.ops.iter().enumerate() {
            let i = i as u32;
            if op.props.get("bEnabled") == Some(&KVal::Bool(false)) {
                vm.st[i as usize].disabled = true;
            }
            if op.class == "SeqEvent_RemoteEvent" {
                if let Some(KVal::Str(n)) = op.props.get("EventName") {
                    vm.remote.entry(n.to_ascii_lowercase()).or_default().push(i);
                }
            }
            if let Some(KVal::Actor(a)) = op.props.get("Originator") {
                vm.events_of.entry(*a).or_default().push(i);
            } else if op.class == "DisSeqEvent_DialogOutputs" {
                if let Some(KVal::Str(t)) = op.props.get("m_pDialogTree") {
                    vm.tree_events.entry(t.clone()).or_default().push(i);
                }
            }
            let mut seen = HashSet::new();
            for o in &op.outputs {
                for &(t, inp, _) in &o.links {
                    let _ = seen.insert((t, inp));
                }
            }
            for (t, _) in seen {
                if let Some(c) = vm.linked_inputs.get_mut(t as usize) {
                    *c += 1;
                }
            }
        }
        // (a subsequence's external variable under a name of its own too: the Coldridge cell
        // lockers' `Solution01`, each its own sequence's link)
        for (i, v) in g.vars.iter().enumerate() {
            if !v.name.is_empty() && !v.class.contains("Named") {
                vm.named.entry(v.name.to_ascii_lowercase()).or_default().push(i as u32);
            }
        }
        for (i, a) in g.actors.iter().enumerate() {
            let i = i as u32;
            if let Some(s) = a.spawner {
                vm.spawner_actor.insert(s, i);
            }
            if let Some(p) = a.pickup {
                vm.pickup_actor.insert(p, i);
            }
            for &inst in &a.instances {
                vm.instance_actor.entry(inst).or_default().push(i);
            }
            for &p in &a.particles {
                vm.particle_actor.insert(p, i);
            }
            // (a volume colliding with nothing as it starts: touches nobody, blocks nothing, till the
            // scripts change it)
            if a.volume.and_then(|v| scene_volumes.get(v as usize)).is_some_and(|v| v.off) {
                vm.starts_off.insert(i);
            }
            let touched = vm.events_of.get(&i).map(|evs| evs.iter().any(|&e| g.ops[e as usize].class.contains("Touch"))).unwrap_or(false);
            if let (true, Some(vol)) = (touched, a.volume.and_then(|v| scene_volumes.get(v as usize))) {
                let hulls: Vec<Collider> = vol
                    .hulls
                    .iter()
                    .filter_map(|h| Collider::convex_hull(&h.iter().map(|p| Vec3::from(*p)).collect::<Vec<_>>()))
                    .collect();
                if !hulls.is_empty() {
                    vm.touch.push((i, hulls));
                }
            }
        }
        vm
    }

    // ------------------------------------------------------------ properties and variables

    /// A story flag (GUID as the level scripts write it).
    pub fn flag(&self, f: &str) -> bool {
        *self.flags.get(f).unwrap_or(&false)
    }
    pub fn flags(&self) -> &HashMap<String, bool> {
        &self.flags
    }

    /// A story flag set from outside the scripts (a favor bought in Daud's store).
    pub fn set_flag(&mut self, flag: &str, value: bool) {
        self.flags.insert(flag.to_string(), value);
    }

    fn prop(&self, op: u32, k: &str) -> Option<&KVal> {
        self.g.ops[op as usize].props.get(k)
    }
    fn pf(&self, op: u32, k: &str) -> Option<f32> {
        match self.prop(op, k)? {
            KVal::Float(f) => Some(*f),
            KVal::Int(i) => Some(*i as f32),
            _ => None,
        }
    }
    fn pi(&self, op: u32, k: &str) -> Option<i32> {
        match self.prop(op, k)? {
            KVal::Int(i) => Some(*i),
            KVal::Float(f) => Some(*f as i32),
            _ => None,
        }
    }
    fn pb(&self, op: u32, k: &str) -> Option<bool> {
        match self.prop(op, k)? {
            KVal::Bool(b) => Some(*b),
            KVal::Int(i) => Some(*i != 0),
            _ => None,
        }
    }
    fn ps(&self, op: u32, k: &str) -> Option<String> {
        match self.prop(op, k)? {
            KVal::Str(s) => Some(s.clone()),
            _ => None,
        }
    }

    /// The variables a (named / external) variable stands for.
    fn storage(&self, v: u32, depth: usize, out: &mut Vec<u32>) {
        let Some(var) = self.g.vars.get(v as usize) else { return };
        if depth > 8 {
            return;
        }
        if var.class.contains("SeqVar_Named") {
            if let Some(KVal::Str(n)) = var.props.get("FindVarName") {
                // the nearest enclosing sequence that has one by that name (each prefab's
                // distraction sequence has its own `DistractedPawn`), else any
                let all: Vec<u32> = self.named.get(&n.to_ascii_lowercase()).cloned().unwrap_or_default();
                let mut scope = var.parent;
                let mut found: Vec<u32> = Vec::new();
                let mut hops = 0;
                while let Some(sq) = scope {
                    found = all.iter().copied().filter(|w| self.g.vars.get(*w as usize).is_some_and(|x| x.parent == Some(sq))).collect();
                    if !found.is_empty() || hops > 16 {
                        break;
                    }
                    hops += 1;
                    scope = self.g.ops.get(sq as usize).and_then(|o| o.parent);
                }
                // (else any but a subsequence's own link, which stands for its caller's)
                if found.is_empty() {
                    found = all.into_iter().filter(|w| self.g.vars.get(*w as usize).is_some_and(|x| !x.class.contains("External"))).collect();
                }
                for w in found {
                    self.storage(w, depth + 1, out);
                }
            }
        } else if var.class.contains("SeqVar_External") {
            let (Some(KVal::Str(label)), Some(parent)) = (var.props.get("VariableLabel"), var.parent) else { return };
            if let Some(op) = self.g.ops.get(parent as usize) {
                for l in &op.vars {
                    if l.desc.eq_ignore_ascii_case(label) {
                        for &w in &l.vars {
                            self.storage(w, depth + 1, out);
                        }
                    }
                }
            }
        } else {
            out.push(v);
        }
    }

    fn value(&self, v: u32) -> Val {
        let class = self.g.vars[v as usize].class.as_str();
        match class {
            "SeqVar_Player" | "DisSeqVar_PlayerPawn" => Val::Player,
            "DisSeqVar_DarknessLevel" => Val::Int(self.darkness),
            "DisSeqVar_Darkness" => Val::Int(self.darkness_score),
            "DisSeqVar_DLC05_Score" => Val::Int(self.challenge_score.clamp(i32::MIN as i64, i32::MAX as i64) as i32),
            "SeqVar_RandomFloat" => {
                let p = &self.g.vars[v as usize].props;
                let get = |k: &str, d: f32| match p.get(k) {
                    Some(KVal::Float(f)) => *f,
                    _ => d,
                };
                let (lo, hi) = (get("Min", 0.0), get("Max", 1.0));
                Val::Float(lo + (hi - lo) * rand::random::<f32>())
            }
            "SeqVar_RandomInt" => {
                let p = &self.g.vars[v as usize].props;
                let get = |k: &str, d: i32| match p.get(k) {
                    Some(KVal::Int(i)) => *i,
                    _ => d,
                };
                let (lo, hi) = (get("Min", 0), get("Max", 100));
                Val::Int(lo + (rand::random::<u32>() % ((hi - lo).max(0) as u32 + 1)) as i32)
            }
            _ => self.vals[v as usize].clone(),
        }
    }

    fn link_vars(&self, op: u32, desc: &str) -> Vec<u32> {
        let mut out = Vec::new();
        // (a few of the packages' older ops call their targets' link "Targets")
        let older = |d: &str| desc == "Target" && d == "Targets";
        for l in &self.g.ops[op as usize].vars {
            if l.desc.eq_ignore_ascii_case(desc) || older(&l.desc) {
                for &v in &l.vars {
                    self.storage(v, 0, &mut out);
                }
            }
        }
        out
    }

    /// Values of an op's variable link (object lists flattened).
    fn read(&self, op: u32, desc: &str) -> Vec<Val> {
        self.link_vars(op, desc).into_iter().flat_map(|v| self.value(v).items()).collect()
    }
    /// An op's variable link's values, or, nothing linked, those set on the op itself (the
    /// property the link writes to: a faction named in `Targets`, `m_Recipients`; the one-shot
    /// dialogue in `m_pDialogOneShot`). An older link goes by the property's own name.
    fn read_or_own(&self, op: u32, desc: &str, prop: &str) -> Vec<Val> {
        if let Some(d) = [desc, prop].into_iter().find(|d| !self.link_vars(op, d).is_empty()) {
            return self.read(op, d);
        }
        let own = |v: &KVal| match v {
            KVal::Str(s) => Some(Val::Str(s.clone())),
            KVal::Actor(a) => Some(Val::Actor(*a)),
            _ => None,
        };
        match self.prop(op, prop) {
            Some(KVal::List(l)) => l.iter().filter_map(own).collect(),
            Some(v) => own(v).into_iter().collect(),
            None => Vec::new(),
        }
    }
    /// Something given, for the next unlock shown (the last few kept).
    fn grant(&mut self, g: crate::challenge::Grant) {
        if self.grants.len() >= 16 {
            self.grants.remove(0);
        }
        self.grants.push(g);
    }

    fn read_f(&self, op: u32, desc: &str, prop: &str, default: f32) -> f32 {
        self.read(op, desc).iter().find_map(|v| v.as_f32()).or_else(|| self.pf(op, prop)).unwrap_or(default)
    }
    fn read_b(&self, op: u32, desc: &str, prop: &str, default: bool) -> bool {
        self.read(op, desc).iter().find_map(|v| v.as_bool()).or_else(|| self.pb(op, prop)).unwrap_or(default)
    }
    /// Write an op's linked variables (what the world measures: a challenge timer's time).
    pub fn write_var(&mut self, op: u32, desc: &str, v: Val) {
        self.write(op, desc, v);
    }

    fn write(&mut self, op: u32, desc: &str, v: Val) {
        for w in self.link_vars(op, desc) {
            self.vals[w as usize] = v.clone();
        }
    }

    // ------------------------------------------------------------ activation

    fn output_index(&self, op: u32, desc: &str) -> Option<usize> {
        self.g.ops[op as usize].outputs.iter().position(|o| o.desc.eq_ignore_ascii_case(desc))
    }

    /// The player's answer to a choice: carry on down that output.
    pub fn choose(&mut self, op: u32, out: usize) {
        if op & CONV_CHOICE != 0 {
            self.answer_conversation(op & !CONV_CHOICE, out);
        } else {
            self.fire(op, out);
        }
    }

    /// Activate the links of an op's output (each input's own delay added, a disabled input
    /// taking nothing).
    fn fire(&mut self, op: u32, out: usize) {
        let g = self.g.clone();
        let Some(o) = g.ops[op as usize].outputs.get(out) else { return };
        for &(t, i, d) in &o.links {
            let input = g.ops.get(t as usize).and_then(|x| x.inputs.get(i as usize));
            if input.is_some_and(|x| x.disabled) {
                continue;
            }
            let d = d + input.map_or(0.0, |x| x.delay);
            if d > 0.0 {
                self.timers.push((d, t, i));
            } else if let Some(c) = &mut self.reached {
                c.push((t, i));
            } else {
                self.activate(t, i, false);
            }
        }
    }

    /// Give an op an impulse: on the stack of ops to run, at its top or its bottom, or, already on
    /// it, where it is (0x006e5050, as roshan's r614/blink research decoded it).
    fn activate(&mut self, op: u32, input: u32, top: bool) {
        match self.queue.iter().rposition(|q| q.0 == op) {
            Some(k) => self.queue.insert(k + 1, (op, input)),
            None if top => self.queue.push_front((op, input)),
            None => self.queue.push_back((op, input)),
        }
    }

    fn fire_desc(&mut self, op: u32, desc: &str) {
        if let Some(i) = self.output_index(op, desc) {
            self.fire(op, i);
        }
    }

    /// Trigger an event op (respects enabling and its trigger count).
    fn event(&mut self, ev: u32, out: usize, instigator: Option<Val>) -> bool {
        self.event_outs(ev, &[out], instigator)
    }

    /// An event activated once through these outputs.
    fn event_outs(&mut self, ev: u32, outs: &[usize], instigator: Option<Val>) -> bool {
        if self.is_inert(ev) {
            return false;
        }
        let out = outs.first().copied().unwrap_or(0);
        let max = self.pi(ev, "MaxTriggerCount").unwrap_or(1);
        // (one leaving a touch volume isn't held back by it)
        let leaving_touch = out == 1 && matches!(self.g.ops[ev as usize].class.as_str(), "SeqEvent_Touch" | "DisSeqEvent_Touch");
        let retrigger = if leaving_touch { 0.0 } else { self.pf(ev, "ReTriggerDelay").unwrap_or(0.0) };
        let now = self.time;
        let s = &mut self.st[ev as usize];
        if s.disabled || max > 0 && s.fired >= max as u32 {
            return false;
        }
        // (not again within `ReTriggerDelay` of its last firing: UE3's `SequenceEvent`, as
        // roshan's r614/blink research notes it)
        if retrigger > 0.0 && s.last.is_some_and(|t| now - t < retrigger) {
            return false;
        }
        s.last = Some(now);
        s.fired += 1;
        if self.trace {
            let op = &self.g.ops[ev as usize];
            info!("kismet: event {}#{ev} ({}) -> {}", op.name, op.class, op.outputs.get(out).map(|o| o.desc.as_str()).unwrap_or("?"));
        }
        if let Some(v) = instigator {
            self.write(ev, "Instigator", v);
        }
        // (an event's go to the bottom of the stack, whatever set it off)
        let reached = self.reached.take();
        for &o in outs {
            self.fire(ev, o);
        }
        self.reached = reached;
        true
    }

    /// Where a script value is: Corvo, a spawner's character, an actor.
    /// A factory's spawn points: its "Spawn Point" (or "Spawn Location") variables' actors, else
    /// its `SpawnPoints`.
    fn factory_points(&self, op: u32) -> Vec<Val> {
        let linked: Vec<Val> = self.read(op, "Spawn Point").into_iter().chain(self.read(op, "Spawn Location")).filter(|v| matches!(v, Val::Actor(_))).collect();
        if !linked.is_empty() {
            return linked;
        }
        match self.prop(op, "SpawnPoints") {
            Some(KVal::List(l)) => l.iter().filter_map(|v| if let KVal::Actor(a) = v { Some(Val::Actor(*a)) } else { None }).collect(),
            _ => Vec::new(),
        }
    }

    /// How many a factory makes at once (`SpawnCount`, the Ex's; one for the plain one).
    fn factory_count(&self, op: u32, class: &str) -> usize {
        if class == "SeqAct_ActorFactoryEx" {
            self.pi(op, "SpawnCount").unwrap_or(1).clamp(1, 16) as usize
        } else {
            1
        }
    }
    fn pos_of(&self, v: &Val) -> Option<Vec3> {
        match v {
            Val::Player => self.player_pos,
            Val::Actor(a) => {
                let ka = self.g.actors.get(*a as usize)?;
                ka.spawner.and_then(|s| self.npc_pos.get(&s).copied()).or_else(|| self.moved.get(a).copied()).or(Some(Vec3::from(ka.position)))
            }
            Val::List(l) => l.iter().find_map(|x| self.pos_of(x)),
            _ => None,
        }
    }

    /// A character (its spawner) began a behaviour (`DisSeqEvent_BehaviorStarted` m_pBehavior:
    /// `DisBehaviorPanic`...): the scripts listening hear it, with it as the instigator.
    pub fn behavior_started(&mut self, spawner: u32, behavior: &str) {
        let Some(&a) = self.spawner_actor.get(&spawner) else { return };
        for ev in self.events_of.get(&a).cloned().unwrap_or_default() {
            if self.g.ops[ev as usize].class != "DisSeqEvent_BehaviorStarted" {
                continue;
            }
            let want = self.ps(ev, "m_pBehavior").unwrap_or_default();
            if want.rsplit('.').next().is_some_and(|w| w.eq_ignore_ascii_case(behavior)) {
                self.event(ev, 0, Some(Val::Actor(a)));
            }
        }
    }

    /// Whether a touch event answers this toucher: characters only where `bPlayerOnly` is off
    /// (not asked of one leaving), and only the kinds its `ClassProximityTypes` names (the
    /// possession proxy: a rat's or a fish's ways), none its `IgnoredClassProximityTypes` names;
    /// only the pawns its `ProximityTweaks` names, none its `IgnoredProximityTweaks`; a body only
    /// with `bAllowDeadPawns` (and only bodies with `m_bOnlyDeadOrSleepingPawns`). As roshan's
    /// r614/blink research decoded the original's touch.
    fn touch_accepts(&self, ev: u32, who: Toucher, leaving: bool) -> bool {
        let classes = |k: &str| -> Vec<String> {
            match self.prop(ev, k) {
                Some(KVal::List(l)) => l.iter().filter_map(|v| if let KVal::Str(s) = v { Some(s.rsplit('.').next().unwrap_or(s).to_ascii_lowercase()) } else { None }).collect(),
                _ => Vec::new(),
            }
        };
        let mine: &[&str] = match who {
            Toucher::Player { proxy: false } => &["dishonoredplayerpawn", "dishonoredpawn", "pawn", "actor"],
            Toucher::Player { proxy: true } => &["dispossessionproxypawn", "dishonoredplayerpawn", "dishonoredpawn", "pawn", "actor"],
            Toucher::Npc { .. } => &["dishonorednpcpawn", "dishonoredpawn", "pawn", "actor"],
        };
        if matches!(who, Toucher::Npc { .. }) && !leaving && self.pb(ev, "bPlayerOnly").unwrap_or(true) {
            return false;
        }
        // (possessing someone, neither he nor they, where it says so)
        let ignored = match who {
            Toucher::Player { proxy } => (proxy || self.possessed.is_some()) && self.pb(ev, "m_bIgnorePossessingPawn") == Some(true),
            Toucher::Npc { spawner, .. } => self.possessed == Some(spawner) && self.pb(ev, "m_bIgnorePossessedPawn") == Some(true),
        };
        if ignored && !leaving {
            return false;
        }
        let down = matches!(who, Toucher::Npc { down: true, .. });
        let only_down = self.pb(ev, "m_bOnlyDeadOrSleepingPawns").unwrap_or(false);
        if (down && !(only_down || self.pb(ev, "bAllowDeadPawns").unwrap_or(false))) || (only_down && !down) {
            return false;
        }
        // (the pawn tweaks it answers, and those it ignores)
        let tweak = match who {
            Toucher::Npc { spawner, .. } => self.npc_pawn.get(&spawner).map(|p| p.to_ascii_lowercase()),
            Toucher::Player { .. } => None,
        };
        let named = |k: &str| -> Option<bool> {
            let Some(KVal::List(l)) = self.prop(ev, k) else { return None };
            let list: Vec<String> = l.iter().filter_map(|v| if let KVal::Str(s) = v { Some(s.to_ascii_lowercase()) } else { None }).collect();
            if list.is_empty() {
                return None;
            }
            Some(tweak.as_ref().is_some_and(|t| list.iter().any(|x| x == t || x.rsplit('.').next() == t.rsplit('.').next())))
        };
        if named("ProximityTweaks") == Some(false) || named("IgnoredProximityTweaks") == Some(true) {
            return false;
        }
        let only = classes("ClassProximityTypes");
        if !only.is_empty() && !only.iter().any(|c| mine.contains(&c.as_str())) {
            return false;
        }
        !classes("IgnoredClassProximityTypes").iter().any(|c| mine.contains(&c.as_str()))
    }

    /// Whether a volume's touch events take no notice of a Blink through it (`m_bIgnoreBlink`).
    fn ignores_blink(&self, actor: u32) -> bool {
        self.events_of.get(&actor).is_some_and(|evs| evs.iter().any(|ev| self.pb(*ev, "m_bIgnoreBlink") == Some(true)))
    }

    /// A volume touched (0) or left (1) by someone; left by everyone, "Empty" (2).
    fn touch_event(&mut self, actor: u32, out: usize, who: Toucher, instigator: Val) {
        for ev in self.events_of.get(&actor).cloned().unwrap_or_default() {
            if matches!(self.g.ops[ev as usize].class.as_str(), "SeqEvent_Touch" | "DisSeqEvent_Touch") && self.touch_accepts(ev, who, out == 1) {
                self.event(ev, out, Some(instigator.clone()));
            }
        }
        if out == 1 && !self.touching.contains(&actor) && !self.npc_touching.iter().any(|(a, _)| *a == actor) {
            for ev in self.events_of.get(&actor).cloned().unwrap_or_default() {
                if matches!(self.g.ops[ev as usize].class.as_str(), "SeqEvent_Touch" | "DisSeqEvent_Touch") && self.g.ops[ev as usize].outputs.len() > 2 {
                    self.event(ev, 2, None);
                }
            }
        }
    }

    /// Turn an event on (0), off (1) or over. A touch event turned on while Corvo already
    /// stands in its volume fires at once (UE3's `bForceOverlapping`, on by default): Emily
    /// sets off for the gazebo when its triggers come on around him.
    fn toggle_event(&mut self, ev: u32, input: u32) {
        let Some(s) = self.st.get_mut(ev as usize) else { return };
        let was = s.disabled;
        s.disabled = match input {
            0 => false,
            1 => true,
            _ => !s.disabled,
        };
        if !(was && !s.disabled) {
            return;
        }
        let class = self.g.ops[ev as usize].class.as_str();
        if !matches!(class, "SeqEvent_Touch" | "DisSeqEvent_Touch") || self.pb(ev, "bForceOverlapping") == Some(false) {
            return;
        }
        if let Some(KVal::Actor(a)) = self.prop(ev, "Originator").cloned() {
            if self.touching.contains(&a) && self.touch_accepts(ev, Toucher::Player { proxy: self.player_proxy }, false) {
                self.event(ev, 0, Some(Val::Player));
            }
            let npcs: Vec<u32> = self.npc_touching.iter().filter(|(v, _)| *v == a).map(|(_, s)| *s).collect();
            for s in npcs {
                if self.touch_accepts(ev, Toucher::Npc { spawner: s, down: self.down_spawners.contains(&s) }, false) {
                    let who = self.spawner_actor.get(&s).map(|x| Val::Actor(*x));
                    self.event(ev, 0, who);
                }
            }
        }
    }

    /// Characters (by spawner) sent to a `DisSeqAct_AIGoToActor`'s destination, as it says: at a
    /// run, not to be interrupted, turned its way once there, making it their home, after it if it
    /// moves.
    fn send(&mut self, op: u32, who: Vec<u32>) {
        // (or shooting, `DisSeqAct_AIShoot`, or teleporting: a save taken as they were)
        if matches!(self.g.ops[op as usize].class.as_str(), "DisSeqAct_AIShoot" | "DisSeqAct_NPCDoTeleportSpell") {
            // (its "Out" already told)
            self.reached = Some(Vec::new());
            self.exec(op, 0);
            self.reached = None;
            return;
        }
        let Some(to) = self.read(op, "Destination").into_iter().next().filter(|_| !who.is_empty()) else { return };
        let flag = |k: &str| self.read_b(op, k, k, true);
        let spot = self.names_spot(op, &to);
        self.ai_fx.push(crate::script_world::AiFx::GoTo {
            op,
            who: who.clone(),
            to,
            run: self.ps(op, "m_DesiredMovementSpeed").is_some_and(|s| s.ends_with("Run")),
            firm: !flag("m_bInterruptable"),
            align: flag("m_bAlignRotation"),
            home: flag("m_bSetNewHomeActor"),
            track: flag("m_bTrackMovingTarget"),
            spot,
            tries: 0,
        });
        self.go_tos.insert(op, who);
    }

    /// An op's `Destination` is a spot: a spawner named itself is one; its character would come by a
    /// `DisSeqVar_SpawnerPawn`.
    fn names_spot(&self, op: u32, to: &Val) -> bool {
        self.link_vars(op, "Destination").first().is_some_and(|v| {
            let var = &self.g.vars[*v as usize];
            var.class == "SeqVar_Object" && matches!((to, var.props.get("ObjValue")), (Val::Actor(a), Some(KVal::Actor(b))) if a == b)
        })
    }

    /// One the scripts sent somewhere has got there (1), found no way (2) or been kept from it (3):
    /// those two are told of each, the first once the last of them has done with it.
    pub fn went(&mut self, op: u32, spawner: u32, out: usize) {
        let Some(who) = self.go_tos.get_mut(&op) else { return };
        let n = who.len();
        who.retain(|s| *s != spawner);
        if who.len() == n {
            return;
        }
        let last = who.is_empty();
        if last {
            self.go_tos.remove(&op);
        }
        if last || out != 1 {
            self.fire(op, out);
        }
    }

    /// The actor a character is to the scripts, by its spawner.
    pub fn actor_of(&self, spawner: u32) -> Option<u32> {
        self.spawner_actor.get(&spawner).copied()
    }

    /// One of them isn't there to be sent.
    pub fn never_went(&mut self, op: u32, spawner: u32) {
        if let Some(who) = self.go_tos.get_mut(&op) {
            who.retain(|s| *s != spawner);
            if who.is_empty() {
                self.go_tos.remove(&op);
            }
        }
    }

    /// Fire one of an op's outputs from outside the scripts (a character vanished).
    pub fn signal(&mut self, op: u32, out: usize) {
        self.fire(op, out);
    }

    /// The actors speaking now.
    pub fn speakers(&self) -> impl Iterator<Item = u32> + '_ {
        self.convs.iter().map(|c| c.0)
    }

    /// Who the characters in conversations face, by their spawners: the speaker the one it is had
    /// with, or its dialogue's first further speaker, and they the speaker; none for one speaking
    /// alone. `held`: only in those that hold their speakers (`m_bIsBlocking`).
    fn facing(&self, held: bool) -> HashMap<u32, Option<u32>> {
        let spawner = |a: u32| self.g.actors.get(a as usize).and_then(|ka| ka.spawner);
        let mut out = HashMap::new();
        for c in &self.convs {
            if held && !self.g.dialog_trees.get(c.1).and_then(|t| t.conversations.get(c.2)).is_some_and(|cv| cv.blocking) {
                continue;
            }
            let others: Vec<u32> = match self.g.dialogs.iter().find(|d| d.actor == c.0) {
                Some(d) => d.others.iter().flatten().copied().collect(),
                None => self.conv_partner.get(&c.0).copied().into_iter().collect(),
            };
            let Some(me) = spawner(self.voice_of(c.0)) else { continue };
            let others: Vec<u32> = others.into_iter().filter_map(spawner).filter(|s| *s != me).collect();
            out.insert(me, others.first().copied());
            out.extend(others.iter().map(|o| (*o, Some(me))));
        }
        out
    }

    /// Whom the lines being said are said to, by their speakers' spawners: a spawner's character
    /// or Corvo (none within), and how (`eDisConvoLookType`).
    fn addressing(&self) -> HashMap<u32, (Option<Option<u32>>, u8)> {
        let spawner = |a: u32| self.g.actors.get(a as usize).and_then(|ka| ka.spawner);
        self.convs
            .iter()
            .filter_map(|c| self.addressed.get(&c.0))
            .filter_map(|a| {
                let to = match a.to {
                    None => None,
                    Some(None) => Some(None),
                    Some(Some(t)) => Some(Some(spawner(t)?)),
                };
                Some((spawner(a.by)?, (to, a.look)))
            })
            .collect()
    }

    /// The characters in a conversation now, by their spawners: each one played's speaker, a
    /// one-shot's own speaker and its others (`m_MeSpeaker`, `m_OtherSpeakers`), the characters
    /// it answers for.
    pub fn conversing(&self) -> HashSet<u32> {
        let mut out = HashSet::new();
        for c in &self.convs {
            let mut actors = vec![c.0];
            if let Some(d) = self.g.dialogs.iter().find(|d| d.actor == c.0) {
                actors.extend(d.me);
                actors.extend(d.others.iter().flatten().copied());
            }
            actors.extend(self.conv_partner.get(&c.0));
            actors.extend(self.pawn_oneshot.iter().filter(|(_, o)| **o == c.0).map(|(p, _)| *p));
            out.extend(actors.iter().filter_map(|a| self.g.actors.get(*a as usize).and_then(|ka| ka.spawner)));
        }
        out
    }

    /// Whether the character `actor` answers being talked to (its tree's "player used" hook). (Not
    /// while it is having a conversation, its everyday one not the like of it: conversations are of
    /// high priority, and only a bark gives way, as roshan's r614/blink research decoded the
    /// speakers' availability, 0x00c9aec0; before, "Talk" stayed up all through one told by the
    /// level's own words for it.)
    pub fn talkable(&self, actor: u32) -> bool {
        let having = |c: &u32| self.voice_of(*c) == actor || self.g.dialogs.iter().find(|d| d.actor == *c).is_some_and(|d| d.others.contains(&Some(actor)));
        if self.convs.iter().any(|c| having(&c.0) && self.g.dialog_trees.get(c.1).and_then(|t| t.conversations.get(c.2)).is_some_and(|cv| !cv.label.is_empty())) {
            return false;
        }
        self.talkers(actor).into_iter().any(|(actor, tree)| {
            let Some(t) = self.g.dialog_trees.get(tree) else { return false };
            !self.convs.iter().any(|c| c.0 == actor)
                && t.nodes.iter().any(|n| matches!(&n.kind, dhcook::format::KDialogNodeKind::Hook { hook, .. } if hook == "DDH_PLAYER_USED") && n.outs.iter().any(|o| self.leads(actor, tree, *o, 0)))
        })
    }

    /// Whether a tree's graph leads anywhere now from a node: to a conversation that can be had, or
    /// to something for the scripts. (Nothing is changed by the asking; a branch leads where any of
    /// its ways does.)
    fn leads(&self, speaker: u32, tree: usize, node: i32, depth: u32) -> bool {
        use dhcook::format::KDialogNodeKind as K;
        if node < 0 || depth > 40 {
            return false;
        }
        let Some(t) = self.g.dialog_trees.get(tree) else { return false };
        let Some(n) = t.nodes.get(node as usize) else { return false };
        let on = |i: usize| self.leads(speaker, tree, n.outs.get(i).copied().unwrap_or(-1), depth + 1);
        match &n.kind {
            K::Conversation(c) => t.conversations.get(*c as usize).is_some_and(|cv| {
                !(cv.once && self.fired_convs.contains(&cv.path)
                    || cv.not_in_combat && self.player_combat
                    || cv.near.is_some_and(|r| !self.player_near(speaker, r))
                    || self.speaker_down(speaker)
                    || self.barred(speaker, cv, None))
            }),
            K::StoryFlag(f) => on(if self.flag(f) { 1 } else { 0 }),
            K::Fired(p) => on(if self.fired_convs.contains(p) { 1 } else { 0 }),
            K::TimeLimit(s) => on(if self.node_time.get(&(tree, node as u32)).is_some_and(|t0| self.time - t0 < *s) { 1 } else { 0 }),
            K::Darkness(level) => on(darkness_branch(self.darkness, *level)),
            K::SetStoryFlag(_) | K::Remote(_) => true,
            K::Fallback => false,
            K::Branch(_) | K::Hook { .. } | K::Pass => (0..n.outs.len()).any(on),
        }
    }

    /// Whose trees answer a character talked to: the one-shot dialogue it speaks for
    /// (`m_MeSpeaker`: the level's own words for the moment, Samuel's "Ready to go?" at the Hound
    /// Pits' dock), then the level's own for it (`m_pDialogVoiceData`), then its everyday
    /// voice's (what it says any time): each the speaker and its tree.
    fn talkers(&self, actor: u32) -> Vec<(u32, usize)> {
        let mut out = Vec::new();
        out.extend(self.pawn_oneshot.get(&actor).and_then(|o| Some((*o, *self.speaker_tree.get(o)?))));
        out.extend(self.level_tree.get(&actor).map(|t| (actor, *t)));
        out.extend(self.speaker_tree.get(&actor).map(|t| (actor, *t)));
        out
    }

    /// Whether a character speaks a tree (object path): the level's own for it, or its voice's.
    fn speaks(&self, actor: u32, tree: &str) -> bool {
        [self.level_tree.get(&actor), self.speaker_tree.get(&actor)].into_iter().flatten().any(|t| self.g.dialog_trees.get(*t).is_some_and(|t| t.path == tree))
    }

    /// The conversation of a tree (object paths) a character's bark leads to, if it can be had
    /// now: with the one who set it off (`with`), where that one speaks the tree it names
    /// (`DisConv_InitiatorSpeaker`), neither down nor in another conversation. By spawner.
    fn conversation_between(&self, speaker: u32, with: Option<u32>, tree: &str, conv: &str) -> Option<(u32, Option<u32>, usize, u32)> {
        let ti = *self.tree_by_path.get(tree)?;
        let t = self.g.dialog_trees.get(ti)?;
        let ci = t.conversations.iter().position(|c| c.path == conv)?;
        let cv = &t.conversations[ci];
        let me = *self.spawner_actor.get(&speaker)?;
        let other = with.and_then(|s| self.spawner_actor.get(&s).copied());
        let taken = self.conversing();
        if taken.contains(&speaker) || with.is_some_and(|s| taken.contains(&s)) || self.speaker_down(me) || other.is_some_and(|a| self.speaker_down(a)) {
            return None;
        }
        if cv.once && self.fired_convs.contains(&cv.path) || cv.not_in_combat && self.player_combat || cv.near.is_some_and(|r| !self.player_near(me, r)) || self.barred(me, cv, other) {
            return None;
        }
        if let Some(p) = &cv.partner {
            if !other.is_some_and(|a| self.speaks(a, p)) {
                return None;
            }
        }
        Some((me, other, ti, ci as u32))
    }

    /// Whether a character's bark can lead to that conversation now.
    pub fn can_converse(&self, speaker: u32, with: Option<u32>, tree: &str, conv: &str) -> bool {
        self.conversation_between(speaker, with, tree, conv).is_some()
    }

    /// A character's bark led to a conversation of its tree: it is had, with who set it off.
    pub fn converse(&mut self, speaker: u32, with: Option<u32>, tree: &str, conv: &str) {
        if let Some((me, other, t, c)) = self.conversation_between(speaker, with, tree, conv) {
            self.start_conversation(me, t, c);
            if let Some(o) = other {
                self.conv_partner.insert(me, o);
            }
        }
    }

    /// A character's bark came to an output of its tree (`DisConv_KismetActivateRemoteEvent`).
    pub fn bark_output(&mut self, speaker: u32, tree: &str, name: &str) {
        let tree = self.tree_by_path.get(tree).copied();
        let actor = self.spawner_actor.get(&speaker).copied();
        if self.trace {
            info!("kismet: a bark of spawner {speaker} comes to its output {name}");
        }
        if !self.dialog_output(actor, tree, name) {
            for ev in self.remote.get(&name.to_ascii_lowercase()).cloned().unwrap_or_default() {
                self.event(ev, 0, actor.map(Val::Actor));
            }
        }
    }

    /// A character's bark set a story flag.
    pub fn bark_flag(&mut self, flag: String) {
        self.flags.insert(flag, true);
    }

    /// A line as a character recorded it: its own voices' recording of the one the conversation
    /// names, else that one.
    fn recorded(&self, by: Option<u32>, event: &str) -> String {
        let own = by.and_then(|a| self.speaker_voices.get(&a)).into_iter().flatten().flatten().find_map(|v| self.recordings.get(*v as usize)?.get(event));
        own.cloned().unwrap_or_else(|| event.to_string())
    }

    /// Who says a conversation's lines of a speaker slot (`dhcook`'s `speaker_slot`): the tree's
    /// own speaker, the one it is had with, a one-shot's further speakers in turn (one with no
    /// character: the dialogue actor, where it stands); none, the player.
    fn slot_speaker(&self, owner: u32, slot: i32) -> Option<u32> {
        match slot {
            0 | -1 => Some(self.voice_of(owner)),
            1 => Some(self.conv_partner.get(&owner).copied().unwrap_or(owner)),
            2 => None,
            s => match self.g.dialogs.iter().find(|d| d.actor == owner) {
                Some(d) => d.others.get(s as usize - 3).map(|a| a.unwrap_or(owner)),
                None => Some(owner),
            },
        }
    }

    /// The player talks to `actor`: the "player used" hook of the first of its trees with
    /// something to say picks it (before, a character with a voice of its own never spoke its
    /// one-shot's words: Samuel gossiped at the dock and never offered to set out).
    pub fn talk(&mut self, actor: u32) -> bool {
        let g = self.g.clone();
        for (actor, tree) in self.talkers(actor) {
            let Some(t) = g.dialog_trees.get(tree) else { continue };
            self.walk_speaker = Some(actor);
            self.walk_fallback = false;
            let mut hooked = false;
            for (ni, n) in t.nodes.iter().enumerate() {
                if matches!(&n.kind, dhcook::format::KDialogNodeKind::Hook { hook, .. } if hook == "DDH_PLAYER_USED") {
                    hooked = true;
                    if let Some(c) = self.walk_tree(tree, ni as i32, 0) {
                        self.start_conversation(actor, tree, c);
                        return true;
                    }
                    if self.trace {
                        let path: Vec<String> = self.trace_walk(tree, ni as i32, 0);
                        info!("kismet: talk to {} ({}): nothing to say along {:?}", actor, t.path, path);
                    }
                }
            }
            // (a tree that answers but says nothing ends it, unless its walk gave way to the next,
            // `DisConv_TryFallbackTree`, as roshan's r614/blink research found the hook search
            // goes, 0x00ca5150 / 0x00ca7b20: a one-shot's words for a moment, once said, leave the
            // character silent where they don't hand back to its own)
            if hooked && !self.walk_fallback {
                return false;
            }
        }
        false
    }

    /// The player seen at a thing (`thing`: taken, used) by the characters `seers` (spawners):
    /// each one's trees in turn, the hook minding that thing (`DDH_WITNESSED_INTERACTION`)
    /// takes its way. Granny Rags seals her door and attacks as Corvo takes her painting before
    /// her eyes; Lady Boyle's guests have a word for him.
    pub fn witnessed(&mut self, thing: u32, seers: &[u32]) {
        use dhcook::format::{KDialogNodeKind, KHookPoll};
        let g = self.g.clone();
        let Some(name) = g.actors.get(thing as usize).map(|a| a.name.as_str()) else { return };
        for s in seers {
            let Some(pawn) = self.spawner_actor.get(s).copied() else { continue };
            for (actor, tree) in self.talkers(pawn) {
                let Some(t) = g.dialog_trees.get(tree) else { continue };
                let found = t.nodes.iter().find_map(|n| match &n.kind {
                    KDialogNodeKind::Hook { poll: Some(KHookPoll::Witness(things)), .. } => Some((n, things)),
                    _ => None,
                });
                let Some((n, things)) = found else { continue };
                let k = things.iter().position(|x| x == name).unwrap_or(things.len());
                if self.trace {
                    info!("kismet: {} sees the player at {name}: output {k} of {}", g.actors[pawn as usize].name, t.path);
                }
                self.walk_speaker = Some(actor);
                self.walk_fallback = false;
                if let Some(c) = self.walk_tree(tree, n.outs.get(k).copied().unwrap_or(-1), 0) {
                    self.start_conversation(actor, tree, c);
                }
                if !self.walk_fallback {
                    break;
                }
            }
        }
    }

    /// Whether `actor` has a use event that can still fire (characters the player can talk to).
    pub fn usable(&self, actor: u32) -> bool {
        self.events_of.get(&actor).is_some_and(|evs| {
            evs.iter().any(|&ev| {
                let op = &self.g.ops[ev as usize];
                let max = self.pi(ev, "MaxTriggerCount").unwrap_or(1);
                let s = &self.st[ev as usize];
                matches!(op.class.as_str(), "DisSeqEvent_Used" | "SeqEvent_Used") && !s.disabled && (max <= 0 || s.fired < max as u32)
            })
        })
    }

    /// A usable's `DisSeqEvent_Used` on its output `out` (its stages, then "Used But Locked",
    /// "Started Holding", "Stopped Holding", 0x00A4EB00): only where the event has it.
    /// One of the scripts' own usable objects is locked now.
    pub fn scripted_locked(&self, actor: u32) -> bool {
        self.scripted_locked.contains(&actor)
    }

    /// A trigger to be used now: its event on and not spent, and its collision.
    pub fn trigger_on(&self, actor: u32) -> bool {
        self.usable(actor) && self.collides(actor, self.starts_off.contains(&actor))
    }

    /// A usable object the scripts turned off.
    pub fn usable_off(&self, actor: u32) -> bool {
        self.usables_off.contains(&actor)
    }

    pub fn used_out(&mut self, actor: u32, out: usize) {
        for ev in self.events_of.get(&actor).cloned().unwrap_or_default() {
            let op = &self.g.ops[ev as usize];
            if op.class == "DisSeqEvent_Used" && out < op.outputs.len() {
                self.event(ev, out, Some(Val::Player));
            }
        }
    }

    /// Fire the events of class `classes` that `actor` originates, on output `out`.
    pub fn actor_event(&mut self, actor: u32, classes: &[&str], out: OutSel, instigator: Option<Val>) {
        let evs = self.events_of.get(&actor).cloned().unwrap_or_default();
        for ev in evs {
            let class = self.g.ops[ev as usize].class.clone();
            if !classes.iter().any(|c| class == *c) {
                continue;
            }
            let outs: Vec<usize> = match out {
                OutSel::Index(i) => vec![i],
                OutSel::Desc(d) => self.output_index(ev, d).into_iter().collect(),
                OutSel::All => (0..self.g.ops[ev as usize].outputs.len()).collect(),
            };
            if !outs.is_empty() {
                self.event_outs(ev, &outs, instigator.clone());
            }
        }
    }

    /// A task's state changed: its `DisSeqEvent_TaskStateChanged` events on the new state's output.
    fn task_state_changed(&mut self, path: &str, state: TaskState) {
        let g = self.g.clone();
        for (ev, e) in g.ops.iter().enumerate() {
            if e.class == "DisSeqEvent_TaskStateChanged" && matches!(e.props.get("m_pTask"), Some(KVal::Str(p)) if p == path) {
                if let Some(i) = self.output_index(ev as u32, &format!("{state:?}")) {
                    self.event(ev as u32, i, None);
                }
            }
        }
    }

    /// A whale oil tank hurt, but not burst (`DisSeqEvent_WhaleOilBattery`'s "Damage Taken").
    pub fn tank_hurt(&mut self, instance: u32) {
        for a in self.instance_actor.get(&instance).cloned().unwrap_or_default() {
            self.actor_event(a, &["DisSeqEvent_WhaleOilBattery"], OutSel::Desc("Damage Taken"), Some(Val::Player));
        }
    }

    /// Something took damage (UE3 `SeqEvent_TakeDamage.HandleDamage`): each of its damage
    /// events taking that type (one of its `DamageTypes`, else none of its
    /// `IgnoreDamageTypes`, by class lineage) and at least its `MinDamageAmount` adds it up,
    /// firing once the sum reaches its `DamageThreshold` (100) and adding the sum to its
    /// "Damage Taken". Only Corvo's blows count where `bPlayerOnly` (the default).
    pub fn take_damage(&mut self, actor: u32, class: &str, amount: f32, by_player: bool) {
        // (whoever the scripts made answerable for its damage: Corvo, for a PA speaker he
        // shot down and its fall, `SeqAct_SetDamageInstigator`)
        let by_player = by_player || matches!(self.instigators.get(&actor), Some(Val::Player));
        for ev in self.events_of.get(&actor).cloned().unwrap_or_default() {
            let op = &self.g.ops[ev as usize];
            if op.class != "SeqEvent_TakeDamage" || self.is_inert(ev) || self.st[ev as usize].disabled {
                continue;
            }
            if amount < self.pf(ev, "MinDamageAmount").unwrap_or(0.0) || !by_player && self.pb(ev, "bPlayerOnly").unwrap_or(true) {
                continue;
            }
            let types = |k: &str| -> Vec<&str> {
                match op.props.get(k) {
                    Some(KVal::List(l)) => l.iter().filter_map(|v| if let KVal::Str(s) = v { s.rsplit('.').next() } else { None }).collect(),
                    _ => Vec::new(),
                }
            };
            let allow = types("DamageTypes");
            let valid = if allow.is_empty() {
                !types("IgnoreDamageTypes").iter().any(|t| crate::worlddamage::is_a(class, t))
            } else {
                allow.iter().any(|t| crate::worlddamage::is_a(class, t))
            };
            if !valid {
                continue;
            }
            let sum = *self.damage_acc.entry(ev).and_modify(|d| *d += amount).or_insert(amount);
            if sum >= self.pf(ev, "DamageThreshold").unwrap_or(100.0) && self.event(ev, 0, by_player.then_some(Val::Player)) {
                let taken = self.read(ev, "Damage Taken").iter().find_map(|v| v.as_f32()).unwrap_or(0.0);
                self.write(ev, "Damage Taken", Val::Float(taken + sum));
                self.damage_acc.insert(ev, 0.0);
            }
            if std::env::var("DH_DAMAGE_LOG").is_ok() {
                info!("damage: {} {class} {amount:.1} -> {} ({sum:.1} of {:.1})", self.g.actors.get(actor as usize).map(|a| a.name.as_str()).unwrap_or("?"), self.g.ops[ev as usize].name, self.pf(ev, "DamageThreshold").unwrap_or(100.0));
            }
        }
    }

    /// The actors with damage events (`SeqEvent_TakeDamage`).
    pub fn damage_listeners(&self) -> Vec<u32> {
        let mut out: Vec<u32> = self.events_of.iter().filter(|(_, evs)| evs.iter().any(|&e| self.g.ops[e as usize].class == "SeqEvent_TakeDamage")).map(|(&a, _)| a).collect();
        out.sort_unstable();
        out
    }
    pub fn actor_of_spawner(&self, spawner: u32) -> Option<u32> {
        self.spawner_actor.get(&spawner).copied()
    }

    /// Corvo used something: the scripts listening to everything he uses
    /// (`DisSeqEvent_Interact` without an originator: the Prison's "Take a weapon") hear
    /// what.
    fn interacted(&mut self, actor: u32) {
        let evs: Vec<u32> = self.g.ops.iter().enumerate().filter(|(_, o)| o.class == "DisSeqEvent_Interact" && !o.props.contains_key("Originator")).map(|(i, _)| i as u32).collect();
        for ev in evs {
            self.write(ev, "InteractedObject (Output)", Val::Actor(actor));
            self.event(ev, 0, Some(Val::Player));
        }
    }

    /// Run queued activations (bounded, in case of loops), as the engine's `ExecuteActiveOps` does
    /// (0x00700740, as roshan's r614/blink research decoded it): the top op of the stack with every
    /// input it has been given, then what its outputs reach on top of the rest, the first link of the
    /// first output next. Whatever an op leads to is thus done before its neighbour's turn, and one
    /// given the same input twice in the meantime takes the second once that is done. (Before, all of
    /// one step ran before any of the next, each activation by itself: Lord Shaw's duel was counted
    /// down twice over, its gate let through again before it was told to close.)
    fn pump(&mut self) {
        let mut steps = 0;
        while let Some((op, input)) = self.queue.pop_front() {
            steps += 1;
            if steps > 20000 {
                warn!("kismet: too many activations in one frame, dropping {}", self.queue.len());
                self.queue.clear();
                break;
            }
            if self.is_inert(op) {
                continue;
            }
            let mut inputs = vec![input];
            let mut again = Vec::new();
            while let Some((_, i)) = self.queue.pop_front_if(|q| q.0 == op) {
                if inputs.contains(&i) { &mut again } else { &mut inputs }.push(i);
            }
            for i in again.into_iter().rev() {
                self.queue.push_front((op, i));
            }
            if inputs.len() > 1 {
                let class = self.g.ops[op as usize].class.as_str();
                match class {
                    // (opened, closed or turned over before what comes in is let through)
                    "SeqAct_Gate" => inputs.sort_by_key(|i| if *i == 0 { 9 } else { *i }),
                    // (on, else off, else the other)
                    "SeqAct_Toggle" | "SeqAct_ToggleCinematicMode" | "SeqAct_ToggleInput" | "SeqAct_ToggleHUD" | "DisSeqAct_SetStoryFlag" => {
                        inputs.sort();
                        inputs.truncate(1);
                    }
                    _ => inputs.sort(),
                }
            }
            self.reached = Some(Vec::new());
            for i in inputs {
                self.exec(op, i);
            }
            for (t, i) in self.reached.take().unwrap_or_default().into_iter().rev() {
                self.activate(t, i, true);
            }
        }
    }

    /// A streamed level that's out (its scripts asleep).
    pub fn level_out(&self, name: &str) -> bool {
        self.inert.iter().any(|(_, _, n)| n.eq_ignore_ascii_case(name))
    }

    /// An op of a streamed sublevel that isn't loaded.
    fn is_inert(&self, op: u32) -> bool {
        self.inert.iter().any(|(a, b, _)| op >= *a && op < *b)
    }

    /// Stream a sublevel in: its scripts wake (their level-loaded events fire) and its
    /// characters appear.
    pub fn load_level(&mut self, name: &str) {
        let Some(i) = self.inert.iter().position(|(_, _, n)| n.eq_ignore_ascii_case(name)) else { return };
        let (a, b, n) = self.inert.remove(i);
        info!("kismet: level {n} streams in");
        for op in a..b {
            if self.g.ops[op as usize].class == "SeqEvent_LevelLoaded" {
                self.event(op, 0, None);
                self.st[op as usize].fired = 0;
                self.event(op, 1, None);
            }
        }
        self.effects.push(Effect::Stream(n, true));
    }

    /// Stream a sublevel out.
    pub fn unload_level(&mut self, name: &str) {
        if self.inert.iter().any(|(_, _, n)| n.eq_ignore_ascii_case(name)) {
            return;
        }
        let Some((n, _, a, b)) = self.level_ops.iter().find(|(n, s, _, _)| *s && n.eq_ignore_ascii_case(name)).cloned() else { return };
        info!("kismet: level {n} streams out");
        self.inert.push((a, b, n.clone()));
        self.effects.push(Effect::Stream(n, false));
    }

    fn exec(&mut self, op: u32, input: u32) {
        let Some(o) = self.g.ops.get(op as usize) else { return };
        let class = o.class.clone();
        if self.trace {
            info!("kismet: {}#{op} ({class}) <- {}", o.name, o.inputs.get(input as usize).map(|i| i.desc.as_str()).unwrap_or("?"));
        }
        let g = self.g.clone();
        let opd = &g.ops[op as usize];
        match class.as_str() {
            // ---------------------------------------------------- structure
            "Sequence" | "PrefabSequence" | "PrefabSequenceContainer" => {
                let Some(inp) = opd.inputs.get(input as usize) else { return };
                let ev = inp.linked.or_else(|| {
                    g.ops.iter().position(|e| {
                        e.class == "SeqEvent_SequenceActivated"
                            && e.parent == Some(op)
                            && matches!(e.props.get("InputLabel"), Some(KVal::Str(l)) if l.eq_ignore_ascii_case(&inp.desc))
                    })
                    .map(|i| i as u32)
                });
                if let Some(ev) = ev {
                    self.event(ev, 0, None);
                }
            }
            "SeqAct_FinishSequence" => {
                let Some(parent) = opd.parent else { return };
                let label = self.ps(op, "OutputLabel").unwrap_or_default();
                let outs = &g.ops[parent as usize].outputs;
                let idx = outs.iter().position(|o| o.linked == Some(op)).or_else(|| outs.iter().position(|o| o.desc.eq_ignore_ascii_case(&label)));
                if let Some(i) = idx {
                    self.fire(parent, i);
                }
            }
            "SeqAct_ActivateRemoteEvent" => {
                // (what it names as the instigator, the events take as theirs: a challenge's
                // spawn point for the wave's spawn)
                let instigator = self.read(op, "Instigator").into_iter().find(|v| !matches!(v, Val::None));
                if let Some(name) = self.ps(op, "EventName") {
                    for ev in self.remote.get(&name.to_ascii_lowercase()).cloned().unwrap_or_default() {
                        self.event(ev, 0, instigator.clone());
                    }
                }
                self.fire(op, 0);
            }

            // ---------------------------------------------------- flow control
            "SeqAct_Delay" => match input {
                // (already counting, Start restarts it only with `bStartWillRestart`: off by
                // the class default, so a second Start is ignored)
                0 if !self.pb(op, "bStartWillRestart").unwrap_or(false) && self.latent.iter().any(|l| matches!(l, Latent::Delay { op: o, .. } if *o == op)) => {
                    // (a paused one goes on)
                    self.st[op as usize].paused = false;
                }
                0 => {
                    let d = self.read_f(op, "Duration", "Duration", 1.0).max(0.0);
                    self.latent.retain(|l| !matches!(l, Latent::Delay { op: o, .. } if *o == op));
                    self.st[op as usize].paused = false;
                    self.latent.push(Latent::Delay { op, left: d });
                }
                // Stop: no more, nothing fired; Pause: held (as roshan's r614/blink research
                // decoded the original's Delay)
                1 => {
                    self.latent.retain(|l| !matches!(l, Latent::Delay { op: o, .. } if *o == op));
                }
                _ => {
                    self.st[op as usize].paused = true;
                }
            },
            "SeqAct_Gate" => {
                let open_default = self.pb(op, "bOpen").unwrap_or(true);
                let auto_close = self.pi(op, "AutoCloseCount").unwrap_or(0);
                let s = &mut self.st[op as usize];
                if !s.init {
                    s.init = true;
                    s.gate_open = open_default;
                }
                match input {
                    0 => {
                        if s.gate_open {
                            s.index += 1;
                            if auto_close > 0 && s.index >= auto_close {
                                s.gate_open = false;
                                s.index = 0;
                            }
                            self.fire(op, 0);
                        }
                    }
                    // (opening starts its count again)
                    1 => {
                        s.gate_open = true;
                        s.index = 0;
                    }
                    2 => s.gate_open = false,
                    _ => s.gate_open = !s.gate_open,
                }
            }
            "SeqAct_Switch" => {
                let count = self.pi(op, "LinkCount").unwrap_or(opd.outputs.len() as i32).max(1);
                let inc = self.pi(op, "IncrementAmount").unwrap_or(1);
                let looping = self.pb(op, "bLooping").unwrap_or(false);
                let auto = self.pb(op, "bAutoDisableLinks").unwrap_or(false);
                // (its Index read each time, written back after: the scripts may set it)
                let from_var = self.read(op, "Index").iter().find_map(|v| v.as_f32()).map(|f| f as i32);
                let s = &mut self.st[op as usize];
                if !s.init {
                    s.init = true;
                    s.index = from_var.unwrap_or(1);
                } else if let Some(v) = from_var {
                    s.index = v;
                }
                if input == 1 {
                    s.index = 1;
                    return;
                }
                let idx = s.index;
                let mut next = idx + inc;
                if next > count {
                    next = if looping { 1 } else { count + 1 };
                }
                s.index = next;
                // (an output fired with `bAutoDisableLinks` is off from then on)
                let bit = 1u64 << (idx - 1).clamp(0, 63);
                if idx >= 1 && idx <= count && s.off & bit == 0 {
                    if auto {
                        s.off |= bit;
                    }
                    self.fire(op, (idx - 1) as usize);
                }
                if from_var.is_some() {
                    self.write(op, "Index", Val::Int(next));
                }
            }
            "SeqAct_RandomSwitch" => {
                // one of the outputs still on (`bAutoDisableLinks` turns each off as it fires;
                // Reset, or looping once all are off, turns them back on), as roshan's
                // r614/blink research found the original does
                let n = self.pi(op, "LinkCount").unwrap_or(opd.outputs.len() as i32).clamp(1, 64) as u32;
                let auto = self.pb(op, "bAutoDisableLinks").unwrap_or(false);
                let looping = self.pb(op, "bLooping").unwrap_or(false);
                let s = &mut self.st[op as usize];
                if input == 1 {
                    s.off = 0;
                    return;
                }
                let all = if n >= 64 { u64::MAX } else { (1u64 << n) - 1 };
                if looping && s.off & all == all {
                    s.off = 0;
                }
                let on: Vec<u32> = (0..n).filter(|i| s.off & (1u64 << i) == 0).collect();
                if on.is_empty() {
                    return;
                }
                let pick = on[(rand::random::<u32>() as usize) % on.len()];
                if auto {
                    s.off |= 1u64 << pick;
                }
                self.fire(op, pick as usize);
            }
            "SeqAct_AndGate" => {
                // once everything leading here has come, it fires and stays shut (`bOpen`)
                let need = self.linked_inputs[op as usize].max(1);
                let s = &mut self.st[op as usize];
                if s.init {
                    return;
                }
                s.and_seen |= 1u64 << (input.min(63));
                s.fired += 1;
                if s.fired >= need {
                    s.init = true;
                    self.fire(op, 0);
                }
            }
            "SeqAct_Toggle" => {
                for t in self.read(op, "Target") {
                    // (a physics burst fires on any input: `RB_RadialImpulseActor.OnToggle`)
                    if let Some(ka) = if let Val::Actor(a) = &t { g.actors.get(*a as usize) } else { None } {
                        if let Some(imp) = ka.impulse {
                            self.impulses.push((Vec3::from(ka.position), imp));
                            continue;
                        }
                        if let Some(imp) = ka.line_impulse {
                            self.line_impulses.push((Vec3::from(ka.position), imp));
                            continue;
                        }
                        // (a volume: colliding with things or not, as `Volume.OnToggle`'s
                        // `SetCollision`; a forbidden zone enabled or not)
                        if let (Some(_), Val::Actor(a), None, None) = (ka.volume, &t, ka.item_trigger.as_ref(), ka.fog) {
                            let on = match input {
                                0 => true,
                                1 => false,
                                _ => !self.collides(*a, self.starts_off.contains(a)),
                            };
                            if ka.class == "DisForbiddenZone" {
                                self.zone_toggles.push((t.clone(), on));
                            } else {
                                self.collision.insert(*a, if !on { "COLLIDE_NoCollision" } else if ka.class.contains("Blocking") { "COLLIDE_BlockAll" } else { "COLLIDE_TouchAll" }.to_string());
                            }
                            continue;
                        }
                        // (a usable object: usable or not, as `DishonoredUsableObject.OnToggle`
                        // has it, our reading of its native half. The Draper's Ward water control
                        // station is turned off as the wrench goes on, its valve turned on: before,
                        // the station kept the crosshair and the valve could not be turned)
                        if ka.class == "DishonoredUsableObject" {
                            if let Val::Actor(a) = t {
                                let off = match input {
                                    0 => false,
                                    1 => true,
                                    _ => !self.usables_off.contains(&a),
                                };
                                if off {
                                    self.usables_off.insert(a);
                                } else {
                                    self.usables_off.remove(&a);
                                }
                            }
                            continue;
                        }
                        // (a trigger used with something carried: on, off or the other)
                        if ka.item_trigger.is_some() {
                            if let Val::Actor(a) = t {
                                let on = self.item_on(a);
                                self.item_triggers.insert(a, match input {
                                    0 => true,
                                    1 => false,
                                    _ => !on,
                                });
                            }
                            continue;
                        }
                    }
                    match t {
                        Val::Op(ev) => self.toggle_event(ev, input),
                        v @ Val::Actor(_) => {
                            let on = match input {
                                0 => Some(true),
                                1 => Some(false),
                                _ => None,
                            };
                            self.effects.push(Effect::Light(v, on));
                        }
                        _ => {}
                    }
                }
                // events attached through the Event link
                if let Some(KVal::List(evs)) = self.prop(op, "EventLinks").cloned() {
                    for e in evs {
                        if let KVal::Op(ev) = e {
                            self.toggle_event(ev, input);
                        }
                    }
                }
                for w in self.link_vars(op, "Bool") {
                    let cur = self.vals[w as usize].as_bool().unwrap_or(false);
                    self.vals[w as usize] = Val::Bool(match input {
                        0 => true,
                        1 => false,
                        _ => !cur,
                    });
                }
                self.fire(op, 0);
            }

            // ---------------------------------------------------- variables
            "SeqAct_SetBool" => {
                let v = self.read_b(op, "Value", "DefaultValue", true);
                self.write(op, "Target", Val::Bool(v));
                self.fire(op, 0);
            }
            "SeqAct_SetInt" => {
                let v = self.read_f(op, "Value", "DefaultValue", 0.0) as i32;
                self.write(op, "Target", Val::Int(v));
                self.fire(op, 0);
            }
            "SeqAct_SetFloat" => {
                let v = self.read_f(op, "Value", "DefaultValue", 0.0);
                self.write(op, "Target", Val::Float(v));
                self.fire(op, 0);
            }
            "SeqAct_SetObject" | "SeqAct_SetString" => {
                let v = self.read(op, "Value").into_iter().next().or_else(|| self.prop(op, "DefaultValue").map(Val::from_k)).unwrap_or(Val::None);
                self.write(op, "Target", v);
                self.fire(op, 0);
            }
            "SeqAct_AddInt" | "SeqAct_SubtractInt" | "SeqAct_MultiplyInt" | "SeqAct_DivideInt" | "SeqAct_AddFloat" | "SeqAct_SubtractFloat"
            | "SeqAct_MultiplyFloat" | "SeqAct_DivideFloat" => {
                let a = self.read_f(op, "A", "ValueA", 0.0);
                let b = self.read_f(op, "B", "ValueB", 0.0);
                let r = if class.contains("Add") {
                    a + b
                } else if class.contains("Subtract") {
                    a - b
                } else if class.contains("Multiply") {
                    a * b
                } else if b != 0.0 {
                    a / b
                } else {
                    0.0
                };
                self.write(op, "IntResult", Val::Int(r as i32));
                self.write(op, "FloatResult", Val::Float(r));
                self.fire(op, 0);
            }
            "SeqAct_CastToInt" | "SeqAct_CastToFloat" => {
                let v = self.read_f(op, if class.ends_with("Int") { "Float" } else { "Int" }, "", 0.0);
                self.write(op, "Result", if class.ends_with("Int") { Val::Int(v as i32) } else { Val::Float(v) });
                self.write(op, "IntResult", Val::Int(v as i32));
                self.write(op, "FloatResult", Val::Float(v));
                self.fire(op, 0);
            }

            // ---------------------------------------------------- conditions
            "SeqCond_CompareBool" => {
                let vals = self.read(op, "Bool");
                let all = !vals.is_empty() && vals.iter().all(|v| v.as_bool().unwrap_or(false));
                self.fire(op, if all { 0 } else { 1 });
            }
            "SeqCond_CompareInt" | "SeqCond_CompareFloat" | "SeqCond_Increment" | "SeqCond_IncrementFloat" => {
                // (an increment's counter and comparison: linked as "A" and "B" in this game's
                // scripts, "Counter" and "Comparison" in the engine's)
                let inc = class.contains("Increment");
                let (la, lb) = if inc && opd.vars.iter().any(|l| l.desc == "Counter") { ("Counter", "Comparison") } else { ("A", "B") };
                let mut a = self.read_f(op, la, "ValueA", 0.0);
                if inc {
                    a += self.pf(op, "IncrementAmount").unwrap_or(1.0);
                    let wv = if class.ends_with("Float") { Val::Float(a) } else { Val::Int(a as i32) };
                    self.write(op, la, wv);
                }
                let b = self.read_f(op, lb, "ValueB", 0.0);
                for (i, o) in opd.outputs.iter().enumerate() {
                    let d = o.desc.replace(' ', "");
                    let hit = match d.as_str() {
                        "A<=B" => a <= b,
                        "A>B" => a > b,
                        "A==B" => (a - b).abs() < 1e-4,
                        "A<B" => a < b,
                        "A>=B" => a >= b,
                        "A!=B" => (a - b).abs() >= 1e-4,
                        _ => false,
                    };
                    if hit {
                        self.fire(op, i);
                    }
                }
            }
            "SeqCond_CompareObject" => {
                // every A against every B, an empty object as much as any (none is none: the
                // scripts' loops end when the entry they took is none; before, an empty A never
                // matched, and Corvo's blink-point search in The Brigmore Witches' opening fight
                // never ended)
                let raw = |desc: &str| -> Vec<Val> {
                    self.link_vars(op, desc)
                        .into_iter()
                        .flat_map(|v| match self.value(v) {
                            Val::List(l) => l,
                            x => vec![x],
                        })
                        .collect()
                };
                let (a, b) = (raw("A"), raw("B"));
                let eq = a.iter().all(|x| b.iter().all(|y| x == y));
                self.fire_desc(op, if eq { "A == B" } else { "A != B" });
            }
            "SeqCond_IsAlive" => {
                // the character lives (one out cold does), or is dead or gone: whom his partner
                // follows on, or walks his round without
                let who = self.read(op, "Players");
                let alive = |v: &Val| match v {
                    Val::Player => true,
                    Val::Actor(a) => g.actors.get(*a as usize).and_then(|a| a.spawner).and_then(|s| self.npc_health.get(&s)).is_some_and(|h| *h > 0.0),
                    _ => false,
                };
                let live = who.iter().any(alive);
                self.fire(op, if live { 0 } else { 1 });
            }
            "DisSeqCond_CheckStoryFlag" => {
                let f = self.ps(op, "m_StoryFlag").unwrap_or_default();
                let v = *self.flags.get(&f).unwrap_or(&false);
                self.fire(op, if v { 0 } else { 1 });
            }
            "DisSeqCond_CompareBoolExtended" => {
                // all true (0), none (1), some (2)
                let vals: Vec<bool> = self.read(op, "Bool").iter().map(|v| v.as_bool().unwrap_or(false)).collect();
                let n = vals.iter().filter(|b| **b).count();
                self.fire(op, if !vals.is_empty() && n == vals.len() { 0 } else if n == 0 { 1 } else { 2 });
            }
            "DisSeqCond_IsPlayerInCombat" => self.fire(op, if self.player_combat { 0 } else { 1 }),
            // not the automated test harness
            "DisSeqCond_IsSentinel" => self.fire(op, 1),
            "DisSeqCond_IsDLCUnlocked" => {
                let dlc = self.ps(op, "m_DLCType").unwrap_or_default();
                self.fire(op, if crate::script_world::dlc_installed(&dlc) { 0 } else { 1 });
            }
            "DisSeqCond_PawnIsPossessed" => {
                let possessed = self.possessed;
                let yes = self.read(op, "Pawn").iter().any(|v| matches!(v, Val::Actor(a) if possessed.is_some() && g.actors.get(*a as usize).and_then(|a| a.spawner) == possessed));
                self.fire(op, if yes { 0 } else { 1 });
            }
            "DisSeqAct_AISetPatrol" => {
                let start = self.read_or_own(op, "StartActor", "m_pStartActor").into_iter().find_map(|v| if let Val::Actor(a) = v { Some(a) } else { None });
                let targets = self.read(op, "Target");
                self.ai_fx.push(crate::script_world::AiFx::Patrol { targets, start, stop: input == 1 });
                self.fire(op, 0);
            }
            "DisSeqAct_AISetSenses" => {
                let f = |k: &str| self.pb(op, k).unwrap_or(false);
                let (blind, deaf, numb) = (f("m_bBlind"), f("m_bDeaf"), f("m_bNumb"));
                let targets = self.read(op, "Target");
                self.ai_fx.push(crate::script_world::AiFx::Senses { targets, blind, deaf, numb });
                self.fire(op, 0);
            }
            "DisSeqAct_SetDisposition" => {
                // set, clear, clear all (the class defaults: `Relationship_Enemy`, reciprocated)
                let disp = self.ps(op, "m_Disposition").unwrap_or_else(|| "Relationship_Enemy".into());
                // (a side not linked is the op's own list: 60 of the maps' 380 name a faction so, and
                // before did nothing: the slaughterhouse's Overseers were never at peace with Billie
                // Lurk, and killed her)
                let (targets, recipients) = (self.read_or_own(op, "Target", "Targets"), self.read_or_own(op, "Recipients", "m_Recipients"));
                let reciprocate = self.pb(op, "m_bReciprocate").unwrap_or(true);
                self.ai_fx.push(crate::script_world::AiFx::Disposition { targets, recipients, input: input.min(2) as u8, hostile: disp.contains("Enemy"), reciprocate });
                self.fire(op, 0);
            }
            // (The Brigmore Witches: the sides' own feelings forgotten, back to their factions'
            // standing: the Dead Eels' with Daud's and Edgar Wakefield's)
            "DisDLC07SeqAct_ClearPersonalRelationship" => {
                let (targets, recipients) = (self.read_or_own(op, "Target", "Targets"), self.read_or_own(op, "Recipients", "m_Recipients"));
                self.ai_fx.push(crate::script_world::AiFx::Disposition { targets, recipients, input: 1, hostile: false, reciprocate: true });
                self.fire(op, 0);
            }
            "DisSeqAct_LimitPawnMinHealth" => {
                // (unset: the class's 0, the limit lifted; 38 across the maps let their characters
                // die again so. Before, they were kept at 1 for good)
                let min = self.pi(op, "m_MinimumHealth").unwrap_or(0) as f32;
                let targets = self.read(op, "Target");
                for t in &targets {
                    if let Val::Actor(a) = t {
                        self.min_health.insert(*a, min);
                    }
                }
                self.ai_fx.push(crate::script_world::AiFx::MinHealth { targets, min });
                self.fire(op, 0);
            }
            "SeqAct_ChangeCollision" => {
                // (unset: `COLLIDE_CustomDefault`, the actor's own collision back)
                let ct = self.ps(op, "CollisionType").unwrap_or_else(|| "COLLIDE_CustomDefault".into());
                let targets = self.read(op, "Target");
                for t in &targets {
                    if let Val::Actor(a) = t {
                        if ct == "COLLIDE_CustomDefault" {
                            self.collision.remove(a);
                        } else {
                            self.collision.insert(*a, ct.clone());
                        }
                    }
                }
                self.ai_fx.push(crate::script_world::AiFx::Collision { targets, kind: ct });
                self.fire(op, 0);
            }
            "DisSeqAct_WallofLightControl" | "DisSeqAct_DefenceTower" => {
                // (arc pylons take the same commands: off, on, toggle, switch polarity)
                let targets = self.read(op, "Target");
                self.ai_fx.push(crate::script_world::AiFx::Wall { targets, cmd: input as usize });
                self.fire(op, 0);
            }
            "DisSeqAct_AlarmBell" => {
                let targets = self.read(op, "Target");
                self.ai_fx.push(crate::script_world::AiFx::Bell { targets, on: input == 1 });
                self.fire(op, 0);
            }
            "DisSeqAct_PlugWhaleOilBattery" => {
                let receptacles = self.read(op, "Receptacle");
                self.ai_fx.push(crate::script_world::AiFx::Plug { receptacles, plug: input == 0 });
                self.fire(op, 0);
            }
            "DisSeqAct_ActivateUsable" => {
                // (its goal is the op's own `m_TargetStageIndex`, -1 for the next, and
                // `m_bForceAdvance`, as roshan's r614/blink research decoded 0x00b9aae0; read as a
                // variable link before, never set, so every one moved a single stage on)
                let stage = self.pi(op, "m_TargetStageIndex").filter(|s| *s >= 0);
                let force = self.pb(op, "m_bForceAdvance").unwrap_or(false);
                for t in self.read(op, "Target") {
                    let Val::Actor(a) = t else { continue };
                    match g.actors.get(a as usize).map(|a| a.class.as_str()) {
                        // (an alarm bell rung: Captain Curnow's, the Lord Regent's own)
                        Some("DisAlarmBell") => self.ai_fx.push(crate::script_world::AiFx::Bell { targets: vec![t], on: true }),
                        // (a tap run by whoever washes at it)
                        Some("DisWaterSource") => self.taps.push(a),
                        _ => self.usable_stages.push((a, stage, force)),
                    }
                }
                self.fire(op, 0);
            }
            "SeqAct_AttachToActor" => {
                let detach = self.pb(op, "bDetach").unwrap_or(false);
                let (targets, attachments) = (self.read(op, "Target"), self.read(op, "Attachment"));
                // a trigger attached to a character moves with it (a touch volume, a line of
                // sight's: Edgar Wakefield's on the Undine, found by looking at him)
                let spawner = targets.iter().find_map(|v| if let Val::Actor(a) = v { g.actors.get(*a as usize).and_then(|a| a.spawner) } else { None });
                for at in &attachments {
                    if let Val::Actor(b) = at {
                        let los = g.ops.iter().any(|o| o.class == "SeqEvent_LOS" && o.props.get("Originator") == Some(&KVal::Actor(*b)));
                        let used = || g.ops.iter().any(|o| o.class == "SeqEvent_Used" && o.props.get("Originator") == Some(&KVal::Actor(*b)));
                        if los || self.touch.iter().any(|(a, _)| a == b) || used() {
                            match (detach, spawner) {
                                (false, Some(s)) => {
                                    self.touch_follow.insert(*b, (s, None));
                                }
                                _ => {
                                    self.touch_follow.remove(b);
                                    match targets.iter().find_map(|v| if let Val::Actor(a) = v { Some(*a) } else { None }).filter(|_| !detach) {
                                        Some(a) => self.touch_ride.insert(*b, (a, None)),
                                        None => self.touch_ride.remove(b),
                                    };
                                }
                            }
                        }
                    }
                }
                self.ai_fx.push(crate::script_world::AiFx::Attach { targets, attachments, detach });
                self.fire(op, 0);
            }
            "SeqAct_ToggleCinematicMode" | "DisSeqAct_DLC05_ToggleCinematicMode" => {
                let f = |k: &str| self.pb(op, k).unwrap_or(true);
                let on = match input {
                    0 => Some(true),
                    1 => Some(false),
                    _ => None,
                };
                self.ai_fx.push(crate::script_world::AiFx::Cinematic {
                    on,
                    held: crate::script_world::Held { walk: f("bDisableMovement"), look: f("bDisableTurning"), buttons: f("bDisableInput") },
                    hide_player: f("bHidePlayer"),
                    stripes: !self.pb(op, "m_bHideLetterbox").unwrap_or(false),
                });
                self.fire(op, 0);
            }
            "SeqAct_ActorFactory" | "SeqAct_ActorFactoryEx" if self.prop(op, "factory_pool_actors").is_some() => {
                // a whale oil tank (Oil Drop, Bend Time Massacre): its pool's next, made at each
                // spawn point (`SpawnCount` of them, the Ex's); the scripts' later actions on
                // "Spawned 1".. are on them
                if input == 0 {
                    let pool: Vec<u32> = match self.prop(op, "factory_pool_actors") {
                        Some(KVal::List(l)) => l.iter().filter_map(|v| if let KVal::Int(a) = v { Some(*a as u32) } else { None }).collect(),
                        _ => Vec::new(),
                    };
                    let points = self.factory_points(op);
                    let count = self.factory_count(op, &class);
                    for k in 0..count {
                        let Some(Val::Actor(pa)) = points.get(k % points.len().max(1)).cloned() else { break };
                        let Some(ka) = g.actors.get(pa as usize) else { break };
                        let (pos, rot) = (Vec3::from(ka.position), ka.rotation);
                        let Some(&first) = pool.first() else { break };
                        let n = self.pool_next.entry(first).or_default();
                        let tank = pool[*n % pool.len()];
                        *n += 1;
                        self.tank_spawns.push((tank, pos, rot));
                        if k == 0 {
                            self.write(op, "Spawned", Val::Actor(tank));
                        }
                        self.write(op, &format!("Spawned {}", k + 1), Val::Actor(tank));
                        if class == "SeqAct_ActorFactoryEx" {
                            if let Some(i) = self.output_index(op, &format!("Spawned {}", k + 1)) {
                                self.fire(op, i);
                            }
                        }
                    }
                }
                if input == 0 || class == "SeqAct_ActorFactory" {
                    self.fire(op, 0);
                }
            }
            "SeqAct_ActorFactory" | "SeqAct_ActorFactoryEx" => {
                // what it makes stands at its spawn point: the scripts' later actions on
                // "Spawned" (a PA speaker's announcements) happen there; a pickup it makes lies
                // there, each of `SpawnCount` (the Ex's: the Mystery Man's four clues) at the next
                // point, that point standing for it (its "Spawned" N, its events); before, one
                // was made, at the first
                if input == 0 {
                    let points = self.factory_points(op);
                    let count = self.factory_count(op, &class);
                    let pickup = match self.prop(op, "factory_pickup") {
                        Some(KVal::Int(p)) => Some(*p as u32),
                        _ => None,
                    };
                    for k in 0..count {
                        let Some(pt) = points.get(k % points.len().max(1)).cloned() else { break };
                        // (a sound it makes plays there when started)
                        if let (0, Val::Actor(a), Some(ev)) = (k, &pt, self.ps(op, "ambient_event")) {
                            self.factory_sounds.insert(*a, ev);
                        }
                        if k == 0 {
                            self.write(op, "Spawned", pt.clone());
                        }
                        self.write(op, &format!("Spawned {}", k + 1), pt.clone());
                        if let (Some(p), Val::Actor(a)) = (pickup, &pt) {
                            if let Some(ka) = g.actors.get(*a as usize) {
                                self.ai_fx.push(crate::script_world::AiFx::SpawnPickup { pickup: p, at: Vec3::from(ka.position), actor: Some(*a) });
                            }
                        }
                        if class == "SeqAct_ActorFactoryEx" {
                            if let Some(i) = self.output_index(op, &format!("Spawned {}", k + 1)) {
                                self.fire(op, i);
                            }
                        }
                    }
                    // (a place given as a vector, `SpawnLocations`, the Ex's)
                    if points.is_empty() {
                        if let (Some(p), Some(at)) = (pickup, self.read(op, "SpawnLocations").into_iter().find_map(|v| if let Val::Vec3(p) = v { Some(Vec3::from(dhcook::xform::ue_point(p))) } else { None })) {
                            self.ai_fx.push(crate::script_world::AiFx::SpawnPickup { pickup: p, at, actor: None });
                        }
                        if class == "SeqAct_ActorFactoryEx" {
                            if let Some(i) = self.output_index(op, "Spawned 1") {
                                self.fire(op, i);
                            }
                        }
                    }
                }
                if input == 0 || class == "SeqAct_ActorFactory" {
                    self.fire(op, 0);
                }
            }
            "DisSeqAct_GivePickup" => {
                self.ai_fx.push(crate::script_world::AiFx::GivePickup(op));
                self.fire(op, 0);
            }
            "DisSeqAct_AINoise" => {
                // (how far: the original's loudness table, `GameData::noise_loudness`)
                let loudness = self.ps(op, "m_eNoiseLoudness").unwrap_or_else(|| "EAINoiseLoudness1".into());
                let kind = crate::gameplay::NoiseKind::of_context(&self.ps(op, "m_eNoiseContext").unwrap_or_default());
                let (maker, at) = (self.read(op, "NoiseMaker"), self.read(op, "NoiseLocation"));
                // (its own reach, `EAINoise_CUSTOM_KISMET_SPECIFIED`: the ferry's horn 1,500 m)
                let radius = self.pf(op, "m_fCustomSoundRadius").filter(|_| loudness.contains("CUSTOM")).map(|r| r * 0.01);
                if let Some(kind) = kind {
                    self.ai_fx.push(crate::script_world::AiFx::Noise { maker, at, loudness, radius, kind });
                }
                self.fire(op, 0);
            }
            "DisSeqAct_AIStartDistraction" => {
                let (targets, to) = (self.read(op, "Target"), self.read(op, "Distractor"));
                self.ai_fx.push(crate::script_world::AiFx::Distract { targets, to });
                self.fire(op, 0);
            }
            "DisSeqAct_AISetSuspicionLevel" => {
                let suspecting = self.ps(op, "m_SuspicionLevel").is_some_and(|l| l != "DAISL_None");
                let targets = self.read(op, "Target");
                self.ai_fx.push(crate::script_world::AiFx::Suspicion { targets, suspecting });
                self.fire(op, 0);
            }
            "DisSeqAct_AIDoSearch" => {
                let (targets, around) = (self.read(op, "Target"), self.read(op, "Search Start"));
                self.ai_fx.push(crate::script_world::AiFx::Search { targets, around, abort: input == 1 });
                self.fire(op, 0);
            }
            "DisSeqAct_AIGuard" => {
                let targets = self.read(op, "Target");
                let mut home = self.read(op, "Home Actor");
                if let Some(KVal::Actor(a)) = self.prop(op, "m_pHomeActor") {
                    home.push(Val::Actor(*a));
                }
                // (the class's own: 500 uu)
                let radius = self.pf(op, "m_fGuardAwarenessRadius").unwrap_or(500.0) * 0.01;
                self.ai_fx.push(crate::script_world::AiFx::Guard { targets, home, stop: input == 1, radius });
                self.fire(op, 0);
            }
            "DisSeqAct_NPCDoTeleportSpell" => {
                if input == 0 {
                    let (targets, to) = (self.read(op, "Target"), self.read(op, "Destination"));
                    let set_home = self.pb(op, "m_bSetNewHomeActor").unwrap_or(false);
                    // (less than none: the spell's own, 0)
                    let delay = self.pf(op, "m_fReappearanceDelay").unwrap_or(-1.0).max(0.0);
                    let who = targets.iter().filter_map(|v| if let Val::Actor(a) = v { g.actors.get(*a as usize).and_then(|a| a.spawner) } else { None }).collect();
                    let spot = to.first().is_some_and(|t| self.names_spot(op, t));
                    let unbent = self.pb(op, "m_bAlwaysOutOfBendTime").unwrap_or(false);
                    self.ai_fx.push(crate::script_world::AiFx::Teleport { op, targets, to, spot, delay, set_home, unbent });
                    self.go_tos.insert(op, who);
                    self.fire(op, 0);
                } else {
                    self.ai_fx.push(crate::script_world::AiFx::StopTeleport { op });
                }
            }
            "DisSeqAct_AIClearAttention" => {
                let (targets, from) = (self.read(op, "Target"), self.read(op, "Attention Target"));
                self.ai_fx.push(crate::script_world::AiFx::ClearAttention { targets, from, secs: self.pf(op, "m_fForHowLong").unwrap_or(10.0) });
                self.fire(op, 0);
            }
            "DisSeqAct_AIPsychicAttention" => {
                let (targets, at) = (self.read(op, "Target"), self.read(op, "Attention Target"));
                self.ai_fx.push(crate::script_world::AiFx::Psychic { targets, at, on: input == 0 });
                self.fire(op, 0);
            }
            "DisSeqAct_SetRatSwarmCustomBehavior" => {
                let (swarms, to) = (self.read(op, "Target"), self.read(op, "Action Target"));
                self.ai_fx.push(crate::script_world::AiFx::RatsGo { swarms, to });
                self.fire(op, 0);
                self.latent.push(Latent::After { op, out: 1, left: 4.0 });
            }
            "DisSeqAct_AIShoot" => {
                if input == 0 {
                    let (shooters, target) = (self.read(op, "Target"), self.read(op, "ShotTarget"));
                    // (none given, or less than one: till told to stop, 0x00b63d00 as roshan's
                    // r614/blink research decoded it; before, a single shot)
                    let shots = self.pi(op, "m_iMaxNumShots").filter(|n| *n > 0).map(|n| n as u32);
                    let accuracy = if self.pb(op, "m_bOverrideAccuracy").unwrap_or(false) { self.pf(op, "m_fOverrideAccuracyPercentage").unwrap_or(0.5) } else { 0.8 };
                    let who = shooters.iter().filter_map(|v| if let Val::Actor(a) = v { g.actors.get(*a as usize).and_then(|a| a.spawner) } else { None }).collect();
                    self.ai_fx.push(crate::script_world::AiFx::Shoot { op, shooters, target, shots, accuracy });
                    self.go_tos.insert(op, who);
                    self.fire(op, 0);
                } else {
                    // (no more: nothing said of it)
                    self.go_tos.remove(&op);
                    self.ai_fx.push(crate::script_world::AiFx::HoldFire { op });
                }
            }
            "DisSeqAct_AIDoFollow" => {
                let (targets, leader) = (self.read(op, "Target"), self.read(op, "BehaviorTarget"));
                self.ai_fx.push(crate::script_world::AiFx::Follow { op, targets, leader, stop: input == 1 });
                // ("Aborted" and "Failed" as they come)
                if input != 1 {
                    self.fire(op, 0);
                }
            }
            "DisSeqAct_GameOver" => {
                let reason = self.ps(op, "m_Reason").unwrap_or_default();
                // (`m_fDelay` later: 2 or 3 s for 13 of the maps' 43, as their victim falls)
                let delay = self.pf(op, "m_fDelay").unwrap_or(0.0);
                if self.ending.as_ref().is_none_or(|e| e.0 > delay) {
                    self.ending = Some((delay, reason));
                }
                self.fire(op, 0);
            }
            "DisSeqCond_TaskState" => {
                let task = self.read(op, "Task").into_iter().find_map(|v| if let Val::Str(s) = v { Some(s) } else { None });
                let state = task.and_then(|t| self.tasks.get(&t).map(|s| s.0)).unwrap_or(TaskState::Inactive);
                let name = format!("{state:?}");
                match self.output_index(op, &name) {
                    Some(i) => self.fire(op, i),
                    None => self.fire(op, 0),
                }
            }
            "DisSeqCond_IsObjectiveComplete" | "DisSeqCond_HasObjective" => {
                let obj = self.read(op, "Objective").into_iter().find_map(|v| if let Val::Str(s) = v { Some(s) } else { None }).unwrap_or_default();
                let has = self.objectives.contains(&obj);
                let complete = self.tasks.get(&obj).map(|t| t.0 == TaskState::Completed).unwrap_or(false);
                let yes = if class.contains("Complete") { complete } else { has };
                self.fire(op, if yes { 0 } else { 1 });
            }
            "DisSeqAct_SetPlayerHealth" | "DisSeqAct_SetPlayerMana" => {
                // (the variable over the property; percent of the most)
                let health = class.ends_with("Health");
                let key = if health { "m_Health" } else { "m_Mana" };
                let var = self.read(op, if health { "Health" } else { "Mana" }).into_iter().find_map(|v| match v {
                    Val::Int(i) => Some(i as f32),
                    Val::Float(f) => Some(f),
                    _ => None,
                });
                let v = var.or(self.pi(op, key).map(|i| i as f32)).unwrap_or(100.0);
                self.vitals.push(if health { (Some(v), None) } else { (None, Some(v)) });
                self.fire(op, 0);
            }
            "DisSeqAct_ModifyElixirCount" => {
                let mana = self.ps(op, "m_ElixirType").is_some_and(|t| t.contains("Mana"));
                // (added, or `eDisElixirOp_SetElixirCount`: the Outsider's dream leaves him no mana
                // elixirs, where he was given one; `m_Value` unset is the class's, none)
                let set = self.ps(op, "m_ElixirOp").is_some_and(|o| o.contains("Set"));
                self.elixirs.push((mana, self.pi(op, "m_Value").unwrap_or(0), set));
                self.fire(op, 0);
            }
            "DisSeqAct_GiveUpgrade" => {
                if let Some(u) = self.ps(op, "m_pUpgrade") {
                    let id = u.rsplit('.').next().unwrap_or(&u).to_string();
                    self.grant(crate::challenge::Grant::Upgrade(id.clone()));
                    self.upgrades.push(id);
                }
                self.fire(op, 0);
            }
            "DisSeqAct_BodyShadowKill" => {
                self.ai_fx.push(crate::script_world::AiFx::AshOnDeath { targets: self.read(op, "Target") });
                self.fire(op, 0);
            }
            "DisSeqAct_AISetBrainFlags" => {
                // enable (0) / disable (1) / toggle (2) the flags on the targets
                // (`EDisAIBrainFlags` order)
                const FLAGS: [&str; 6] = ["Combat_DontAttack", "Combat_NoPrimaryAttacks", "Combat_NoRangedAttacks", "Panic_ForbidDespawn", "Panic_Civilian_Disable", "Overseer_DontUseGrenade"];
                let flags: Vec<u8> = match self.prop(op, "m_FlagsToModify") {
                    Some(KVal::List(l)) => l
                        .iter()
                        .filter_map(|v| if let KVal::Str(s) = v { FLAGS.iter().position(|f| s.trim_start_matches("EDisAIBrainFlags_") == *f).map(|i| i as u8) } else { None })
                        .collect(),
                    _ => Vec::new(),
                };
                self.ai_fx.push(crate::script_world::AiFx::BrainFlags { targets: self.read(op, "Target"), flags, input: input as u8 });
                self.fire(op, 0);
            }
            "DisSeqAct_SetPlayerVisSettings" => {
                if let Some(KVal::List(l)) = self.prop(op, "pvs") {
                    if let [KVal::Float(a), KVal::Float(b)] = l.as_slice() {
                        self.player_vis = Some([*a, *b]);
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_OverrideAwarenessDisplay" => {
                // start (0) / stop (1) showing the characters' awareness
                for v in self.read(op, "NPC") {
                    if let Val::Actor(a) = v {
                        if input == 0 {
                            self.awareness_shown.insert(a);
                        } else {
                            self.awareness_shown.remove(&a);
                        }
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_ClearPlayerVisSettings" => {
                self.player_vis = None;
                self.fire(op, 0);
            }
            "DisSeqAct_Highlight" => {
                // highlight (0) / unhighlight (1) the targets
                for v in self.read(op, "Target") {
                    if let Val::Actor(a) = v {
                        if input == 0 {
                            self.highlights.insert(a);
                        } else {
                            self.highlights.remove(&a);
                        }
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_SpawnStealable" => {
                // something put in a character's pocket for Corvo to steal (a key, elixirs)
                if let Some(KVal::Int(p)) = self.prop(op, "factory_pickup").cloned() {
                    self.ai_fx.push(crate::script_world::AiFx::SpawnStealable { pickup: p as u32, targets: self.read(op, "Target") });
                }
                self.fire(op, 0);
            }
            "DisSeqAct_AIDoSimpleBehaviors" => {
                // start (0) / abort (1) a simple behaviour: beg (the default) or panic
                let panic = self.ps(op, "m_eSimpleBehaviorToRun").is_some_and(|b| b.ends_with("Panic"));
                self.ai_fx.push(crate::script_world::AiFx::Simple { targets: self.read(op, "Target"), to: self.read(op, "BehaviorTarget"), panic, start: input == 0 });
                self.fire(op, if input == 0 { 0 } else { 1 });
            }
            "DisSeqAct_WatchTowerShootAtTarget" => {
                // a tower's volley at a target (a character, an actor, Corvo)
                let towers: Vec<String> = self.read(op, "Target").iter().filter_map(|v| if let Val::Actor(a) = v { self.g.actors.get(*a as usize).map(|x| x.name.clone()) } else { None }).collect();
                let at = self.read(op, "Attack Target").iter().find_map(|v| self.position_of(v));
                if let Some(at) = at {
                    for t in towers {
                        self.tower_shots.push((t, at));
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_OpenJournal" => {
                // the journal opens on a tab (the Outsider's dream: the powers after a rune)
                self.open_journal = Some(self.ps(op, "m_Tab").unwrap_or_default());
                self.fire(op, 0);
            }
            "DisSeqAct_BackupAndClearInventory" => {
                // Corvo's things put away (the dream: all but his coins)
                let list = |k: &str| match self.prop(op, k) {
                    Some(KVal::List(l)) => l.iter().filter_map(|v| if let KVal::Str(s) = v { s.rsplit('.').next().map(str::to_string) } else { None }).collect(),
                    _ => Vec::new(),
                };
                self.inventory_ops.push(InventoryOp {
                    put_away: true,
                    upgrades: self.pb(op, "m_bAlsoApplyToUpgrades").unwrap_or(false),
                    keep: [list("m_SkipTheseItems"), list("m_SkipTheseAbstractItem"), list("m_SkipTheseUpgrades")].concat(),
                    keep_notes: self.pb(op, "m_bSkipAllChapterNotes").unwrap_or(false),
                });
                self.has_stash = true;
                // Out, then "Finished (After Unequip)" once his hands are empty (the Hound Pits'
                // trip to the Flooded District goes on from it: found by roshan's r614/blink
                // research)
                self.fire(op, 0);
                self.fire(op, 1);
            }
            "DisSeqAct_RestoreInventoryFromBackup" => {
                // "Out (Instant)", then "Finished (After Unequip)" with his things given back, or
                // "No Backup Found" (before, only the first: Daud's gear in The Brigmore Witches'
                // opening, Corvo's in the Flooded District's refinery and the Outsider's dream's end
                // went no further)
                let had = self.has_stash;
                self.inventory_ops.push(InventoryOp::default());
                self.has_stash = false;
                self.fire(op, 0);
                if let Some(i) = self.output_index(op, if had { "Finished (After Unequip)" } else { "No Backup Found" }) {
                    self.fire(op, i);
                }
            }
            "SeqAct_ToggleHUD" => {
                // show (0) / hide (1) / toggle (2) the whole HUD
                self.effects.push(Effect::HudAll(match input {
                    0 => Some(true),
                    1 => Some(false),
                    _ => None,
                }));
                self.fire(op, 0);
            }
            "DisSeqAct_PostProcess" => {
                // a screen effect of the post-process manager: start (0) / stop (1)
                if let Some(e) = self.ps(op, "m_Effect") {
                    self.post_effects.retain(|x| *x != e);
                    if input == 0 {
                        // (a knock is the manager's timed one, `m_KnockOutTimer`: started, it
                        // runs out of itself; the Prison's torture and blast never stop theirs)
                        if e == "Epp_Knocked" {
                            self.knocked_until = self.time + KNOCK_TIME;
                        }
                        self.post_effects.push(e);
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_UberPostProcess" => {
                // start (0) / stop (1), fading in or out
                if input == 0 {
                    // (at its weight over the level's own: Corvo's sickness, 0.4 of it at first)
                    let weight = self.read_f(op, "m_fWeight", "m_fWeight", 1.0).clamp(0.0, 1.0);
                    self.effects.push(Effect::Post(Some((op, weight)), self.read_f(op, "m_fFadeInTime", "m_fFadeInTime", 0.0)));
                } else {
                    self.effects.push(Effect::Post(None, self.read_f(op, "m_fFadeOutTime", "m_fFadeOutTime", 0.0)));
                }
                self.fire(op, 0);
            }
            "DisSeqAct_ModifyAmmo" => {
                // (Corvo's: the Tower's opening empties his pouches, the Prison's too)
                if self.read(op, "Targets").iter().chain(self.read(op, "Target").iter()).any(|v| matches!(v, Val::Player)) {
                    let how = match self.ps(op, "m_AmmoOp").as_deref() {
                        Some("eDisAmmoOp_SetAmmo") => 1,
                        Some("eDisAmmoOp_RemoveAmmo") => 2,
                        _ => 0,
                    };
                    let list = match self.prop(op, "ammo") {
                        Some(KVal::List(l)) => l
                            .iter()
                            .filter_map(|e| match e {
                                KVal::List(p) => match (p.first(), p.get(1)) {
                                    (Some(KVal::Int(t)), Some(KVal::Int(n))) => Some((*t as u8, *n)),
                                    _ => None,
                                },
                                _ => None,
                            })
                            .collect(),
                        _ => Vec::new(),
                    };
                    self.ammo_mods.push((how, list));
                }
                self.fire(op, 0);
            }
            "DisSeqAct_RemoveKey" => {
                if let Some(k) = self.ps(op, "m_Name") {
                    self.keys_taken.push(k);
                }
                self.fire(op, 0);
            }
            "DisSeqAct_SetObjectiveHidden" => {
                for v in self.read(op, "Objective") {
                    if let Val::Str(path) = v {
                        if let Some(t) = self.tasks.get_mut(&path) {
                            t.1 = true;
                        }
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_TogglePowerWheel" => {
                // enable (0), disable (1), toggle (2)
                self.wheel_off = match input {
                    0 => false,
                    1 => true,
                    _ => !self.wheel_off,
                };
                self.fire(op, 0);
            }
            "SeqAct_AccessObjectList" => {
                // random (0), first (1), last (2), at index (3)
                let list: Vec<Val> = self.read(op, "Object List").into_iter().flat_map(|v| if let Val::List(l) = v { l } else { vec![v] }).filter(|v| !matches!(v, Val::None)).collect();
                if !list.is_empty() {
                    let i = match input {
                        0 => rand::random::<u32>() as usize % list.len(),
                        1 => 0,
                        2 => list.len() - 1,
                        _ => {
                            let i = self.read(op, "Index").into_iter().find_map(|v| if let Val::Int(i) = v { Some(i) } else { None }).unwrap_or(0);
                            (i.max(0) as usize).min(list.len() - 1)
                        }
                    };
                    self.write(op, "Output Object", list[i].clone());
                } else {
                    // (an empty list gives nothing: the scripts' loops that take an entry at
                    // random and remove it until none is left end on it; before, the last entry
                    // stayed, and Corvo's blink-point search in The Brigmore Witches' opening ran
                    // 20000 steps in a frame)
                    self.write(op, "Output Object", Val::None);
                }
                self.fire(op, 0);
            }
            "DisSeqAct_NPCSetMaterials" => {
                // set (0) / clear (1)
                let targets = self.read(op, "NPC(s)");
                self.npc_materials.push((targets, op, input == 0));
                self.fire(op, 0);
            }
            "DisSeqAct_FireProjectile" => {
                // a bolt (or a flare arrow) from one point to another: the streets' crossfire
                let from = self.read(op, "Source").iter().find_map(|v| self.pos_of(v));
                let to = self.read(op, "Target").iter().find_map(|v| self.pos_of(v));
                if let (Some(a), Some(b)) = (from, to) {
                    // (the class's own: 5000 uu/s, 1 damage)
                    let what = self.ps(op, "m_pProjectileTweak").unwrap_or_default().to_ascii_lowercase();
                    let speed = self.pf(op, "m_fProjectileSpeed").unwrap_or(5000.0) * 0.01;
                    let damage = self.pi(op, "m_fProjectileDamage").unwrap_or(1) as f32;
                    self.projectiles.push(ScriptShot { from: a, to: b, what, speed, damage });
                }
                self.fire(op, 0);
            }
            "DisSeqAct_TriggerExplosion" => {
                for t in self.read(op, "Target") {
                    if let Some(p) = self.pos_of(&t) {
                        self.explosions.push((p, op));
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqCond_IsDoorOpen" => {
                // closed (0), open clockwise (1), counter-clockwise (2)
                let door = self.read(op, "Door").into_iter().find_map(|v| if let Val::Actor(a) = v { Some(a) } else { None });
                let out = match door.and_then(|a| self.door_open.get(&a)) {
                    Some(true) => 1,
                    Some(false) => 2,
                    None => 0,
                };
                self.fire(op, out);
            }
            "DisSeqCond_CompareTweaks" => {
                // a character's pawn tweak (or a tweak named outright) against another: the
                // same, one a variant of the other (`Pwn_LadyEmily_TowerEmpress` of
                // `Pwn_LadyEmily`), or not
                // (a thing's: its tweak and those it falls back on, the Prison's sword an
                // `InventoryPickupSwordBase`)
                let lineage = |vm: &Self, v: &Val| -> Vec<String> {
                    match v {
                        Val::Str(s) => vec![s.clone()],
                        Val::Actor(x) => match vm.g.actors.get(*x as usize) {
                            Some(a) => match a.spawner {
                                Some(s) => vm.npc_pawn.get(&s).cloned().into_iter().collect(),
                                None => a.tweaks.clone(),
                            },
                            None => Vec::new(),
                        },
                        _ => Vec::new(),
                    }
                };
                let a = self.read(op, "A").iter().map(|v| lineage(self, v)).find(|l| !l.is_empty()).unwrap_or_default();
                let b = self.read(op, "B").iter().map(|v| lineage(self, v)).find(|l| !l.is_empty()).unwrap_or_default();
                let short = |s: &str| s.rsplit('.').next().unwrap_or(s).to_ascii_lowercase();
                let same = |x: &String, y: &String| x.eq_ignore_ascii_case(y) || short(x) == short(y);
                let out = match (a.first(), b.first()) {
                    (Some(x), Some(y)) if same(x, y) => 0,
                    (Some(x), Some(y)) if a.iter().any(|t| same(t, y)) || b.iter().any(|t| same(t, x)) => 1,
                    (Some(x), Some(y)) if short(x).starts_with(&short(y)) || short(y).starts_with(&short(x)) => 1,
                    _ => 2,
                };
                if self.trace {
                    info!("kismet: compare tweaks {a:?} with {b:?}: {out}");
                }
                self.fire(op, out);
            }
            "DisSeqAct_AddPower" => {
                let name = self.ps(op, "m_PowerName").unwrap_or_default();
                let level = self.pi(op, "m_PowerLevel").unwrap_or(1).clamp(1, 2) as u8;
                self.grant(crate::challenge::Grant::Power(name.clone(), level));
                self.effects.push(Effect::Power(name, level));
                self.fire(op, 0);
            }
            "DisSeqAct_RemovePower" => {
                let name = self.ps(op, "m_PowerName").unwrap_or_default();
                self.effects.push(Effect::Power(name, 0));
                self.fire(op, 0);
            }
            "SeqAct_ModifyObjectList" => {
                // add (0), remove (1), empty (2); the count written back
                let refs = self.read(op, "ObjectRef");
                let lists = self.link_vars(op, "ObjectListVar");
                let mut n = 0;
                for w in lists {
                    let mut items = match &self.vals[w as usize] {
                        Val::List(l) => l.clone(),
                        Val::None => Vec::new(),
                        v => vec![v.clone()],
                    };
                    match input {
                        0 => {
                            for r in &refs {
                                if !matches!(r, Val::None) && !items.contains(r) {
                                    items.push(r.clone());
                                }
                            }
                        }
                        1 => items.retain(|x| !refs.contains(x)),
                        _ => items.clear(),
                    }
                    n = items.len();
                    self.vals[w as usize] = Val::List(items);
                }
                self.write(op, "ListEntriesCount", Val::Int(n as i32));
                self.fire(op, 0);
            }
            "SeqAct_IsInObjectList" => {
                let tests = self.read(op, "Object(s)ToTest");
                let list = self.read(op, "ObjectListVar");
                let all = self.pb(op, "bCheckForAllObjects").unwrap_or(false);
                let found = |v: &Val| list.contains(v);
                let ok = if all { !tests.is_empty() && tests.iter().all(found) } else { tests.iter().any(found) };
                self.fire(op, if ok { 0 } else { 1 });
            }
            "SeqAct_Timer" => {
                // start (0) / stop (1): the time between, written out
                if input == 0 {
                    self.timer_start.insert(op, self.time);
                } else if let Some(t0) = self.timer_start.remove(&op) {
                    self.write(op, "Time", Val::Float(self.time - t0));
                    self.fire(op, 0);
                }
            }
            "DisSeqAct_GetAbstractItemQuantity" => {
                let item = self.ps(op, "m_pItem").unwrap_or_default();
                let short = item.split_once('.').map(|x| x.1.to_string()).unwrap_or(item);
                let n = self.item_counts.get(&short).copied().unwrap_or(0);
                self.write(op, "Quantity", Val::Int(n as i32));
                self.fire(op, 0);
            }
            "DisSeqAct_CancelPlayerActivePower" => {
                self.cancel_powers.push(self.ps(op, "m_pPowerClass").unwrap_or_default());
                self.fire(op, 0);
            }
            "DisSeqAct_BendTime" => {
                // start (0) / stop (1): the world slowed (stopped by default), Corvo not
                // (over `m_fTransitionDuration`, Corvo's own pace too, `m_fPlayerTimeDilation`, under
                // his Bend Time's grade if it's to look so, `BTET_PlayerEffect`)
                let secs = self.pf(op, "m_fTransitionDuration").unwrap_or(0.0);
                let look = self.ps(op, "m_EffectToUse").is_some_and(|e| e.ends_with("PlayerEffect"));
                let to = (input == 0).then(|| (self.pf(op, "m_fWorldTimeDilation").unwrap_or(0.0), self.pf(op, "m_fPlayerTimeDilation").unwrap_or(1.0), look));
                self.bend_time.push((to, secs));
                self.fire(op, 0);
            }
            "DisSeqAct_EquipItemType" => {
                let targets = self.read(op, "Target");
                let item = self.ps(op, "m_pItemTypeToEquip").unwrap_or_default();
                let left = self.ps(op, "m_PreferredUsage").is_some_and(|u| u.ends_with("Secondary"));
                self.equip.push((targets, item, left, self.pb(op, "m_bDoInstantly").unwrap_or(false)));
                self.fire(op, 0);
            }
            "DisSeqAct_SpawnCameraLensEffect" => {
                // spawn (0) / stop looping (1); "Finished" (0) when it is over
                let fades = ["m_fLoopingBlendInTime", "m_fLoopingBlendOutTime"].map(|k| self.read_f(op, k, k, 0.0));
                if fades.iter().any(|t| *t > 0.0) {
                    self.lens_fades.insert(op, fades);
                } else {
                    self.lens_fades.remove(&op);
                }
                if input == 0 {
                    match self.pi(op, "lens_system") {
                        Some(sys) => {
                            let looping = self.pb(op, "lens_looping").unwrap_or(false);
                            let life = self.pf(op, "lens_life").unwrap_or(0.0);
                            self.lens.push((op, Some((sys as u32, looping, life))));
                        }
                        None => self.fire(op, 1),
                    }
                } else {
                    self.lens.push((op, None));
                }
            }
            "DisSeqAct_PlayerTrackTarget" => {
                // start (0) / stop (1)
                self.player_track = if input == 0 {
                    let target = self.read(op, "TrackedTarget");
                    (!target.is_empty()).then(|| PlayerTrack {
                        target,
                        bone: self.ps(op, "m_TrackedBone").map(|b| b.to_string()),
                        // (unset: at once)
                        blend: self.pf(op, "m_fBlendTime").unwrap_or(0.0),
                        hold: self.pb(op, "m_bHoldUntilStopped").unwrap_or(false),
                        free: [self.pf(op, "m_fRotationFreedomYaw").unwrap_or(20.0), self.pf(op, "m_fRotationFreedomPitch").unwrap_or(20.0)],
                        t: 0.0,
                        from: None,
                    })
                } else {
                    None
                };
                self.fire(op, 0);
            }
            "DisSeqAct_NPCMarkForVanish" => {
                let targets = self.read(op, "Target");
                self.vanish.push((targets, op, input == 0));
                self.fire(op, 0);
            }
            "SeqAct_SetMaterial" => {
                if let Some(id) = self.pi(op, "material_id") {
                    let targets = self.read(op, "Target");
                    self.set_materials.push((targets, id as u32));
                }
                self.fire(op, 0);
            }
            "SeqAct_SetMatInstScalarParam" => {
                if let (Some(mi), Some(param)) = (self.ps(op, "MatInst"), self.ps(op, "ParamName")) {
                    let v = self.read_f(op, "ScalarValue", "ScalarValue", 0.0);
                    self.mat_params.push((mi, param, v));
                }
                self.fire(op, 0);
            }
            "DisSeqAct_ToggleHUDElement" => {
                // enable (0) / disable (1); `EDisHudElement` starts with the crosshair
                let el = self.ps(op, "m_HudElement").unwrap_or_else(|| "DHE_Crosshair".into());
                self.effects.push(Effect::Hud(el, input == 0));
                self.fire(op, 0);
            }
            "DisSeqAct_AddKey" => {
                // onto Corvo's ring, by its name
                if let Some(name) = self.ps(op, "m_Name").filter(|n| !n.is_empty()) {
                    // (one taken just before is given back: the Draper's Ward mill's Geezer takes
                    // the Sewer Access Key and hands it over again as his scene ends; before, the
                    // taking was applied after the giving and the sewer door stayed locked)
                    self.keys_taken.retain(|k| !k.eq_ignore_ascii_case(&name));
                    self.effects.push(Effect::Key(name));
                }
                self.fire(op, 0);
            }
            // the world between two things (`bTraceWorld`, not the actors): answered by the
            // world next frame (`trace_done`), "Obstructed" or "Not Obstructed"
            "SeqAct_Trace" => {
                let at = |v: &Vec<Val>, up: bool| v.iter().find_map(|x| self.pos_of(x)).map(|p| if up && !matches!(v.first(), Some(Val::Player)) { p + Vec3::Y * 0.9 } else { p });
                match (at(&self.read(op, "Start"), true), at(&self.read(op, "End"), true)) {
                    (Some(a), Some(b)) => self.traces.push((op, a, b)),
                    _ => self.fire(op, 0),
                }
            }
            "DisDLC06SeqAct_DestroyArcMines" => {
                for v in self.read(op, "Volume(s)") {
                    if let Some(i) = if let Val::Actor(a) = v { g.actors.get(a as usize).and_then(|a| a.volume) } else { None } {
                        self.destroy_mines.push(i);
                    }
                }
                self.fire(op, 0);
            }
            // the pad shaken by the scripts (its waveform, cooked onto the op: `wave`); Stop ends it
            "SeqAct_ForceFeedback" => {
                let wave = match (input, self.g.ops[op as usize].props.get("wave")) {
                    (0, Some(KVal::List(l))) => l
                        .iter()
                        .filter_map(|s| match s {
                            KVal::List(v) => {
                                let n = |k: usize| match v.get(k) {
                                    Some(KVal::Int(i)) => *i,
                                    _ => 0,
                                };
                                let d = match v.get(4) {
                                    Some(KVal::Float(f)) => *f,
                                    _ => 0.0,
                                };
                                Some(dhcook::format::RumbleSample { left: n(0).clamp(0, 255) as u8, right: n(1).clamp(0, 255) as u8, left_fn: n(2) as u8, right_fn: n(3) as u8, duration: d })
                            }
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                crate::rumble::play_wave(wave);
                self.fire(op, 0);
            }
            "DisDLC07SeqAct_IgnoreIdealMaximumCountForCorpseCleanup" => {
                // (the mill's bodies kept however many there are: ours are never cleared away)
                self.fire(op, 0);
            }
            // (its only use, the Drapers Ward mill's, feeds a debug log: the speed read as still)
            "SeqAct_GetVelocity" => {
                self.write(op, "Velocity Mag", Val::Float(0.0));
                self.fire(op, 0);
            }
            "SeqAct_GetDistance" => {
                // (in Unreal units, as the scripts compare it)
                let (a, b) = (self.read(op, "A"), self.read(op, "B"));
                let d = match (a.iter().find_map(|v| self.pos_of(v)), b.iter().find_map(|v| self.pos_of(v))) {
                    (Some(a), Some(b)) => a.distance(b) * 100.0,
                    _ => 0.0,
                };
                if self.trace {
                    info!("kismet: {} distance {d:.0} between {a:?} and {b:?}", self.g.ops[op as usize].name);
                }
                self.write(op, "Distance", Val::Float(d));
                self.fire(op, 0);
            }
            "DisSeqAct_AddInventoryItem" | "DisSeqAct_RemoveInventoryItem" => {
                let add = class == "DisSeqAct_AddInventoryItem";
                let item = self.ps(op, if add { "m_pItemToAdd" } else { "m_pRemoveAllOfType" }).unwrap_or_default();
                let targets = self.read(op, "Target");
                // (what Corvo is given comes to hand unless told not to, `m_bEquipNewItem`: the
                // Heart in the Outsider's dream)
                if add && self.pb(op, "m_bEquipNewItem").unwrap_or(true) && targets.iter().any(|t| matches!(t, Val::Player)) {
                    let it = item.to_ascii_lowercase();
                    let class = [("sword", "DishonoredWepSword"), ("pistol", "DishonoredWepPistol"), ("crossbow", "DisWepCrossbow"), ("heart", "DisGadget_Heart")];
                    if let Some((_, class)) = class.iter().find(|(k, _)| it.contains(k)) {
                        self.equip.push((vec![Val::Player], class.to_string(), *class != "DishonoredWepSword", false));
                    }
                }
                self.ai_fx.push(crate::script_world::AiFx::Arm { targets, item, add });
                // (removal: done at once, and unequipped)
                self.fire(op, 0);
                if !add {
                    self.fire(op, 1);
                }
            }
            "DisSeqAct_NPCTrackTarget" => {
                // start (0), stop (1), reset (2): the character's head follows the target
                let (npcs, target) = (self.read_or_own(op, "NPC", "m_pNPC"), self.read_or_own(op, "TrackedTarget", "m_pTrackedTarget"));
                let turn = self.pb(op, "m_UseFaceTo").unwrap_or(true);
                let part = match self.ps(op, "m_LookAtInfluence").as_deref() {
                    Some("ELAI_Head") => 1,
                    Some("ELAI_Eyes") => 2,
                    _ => 0,
                };
                let how = (part, self.pf(op, "m_LookAtSpeedFactor").unwrap_or(0.5));
                self.ai_fx.push(crate::script_world::AiFx::Track { npcs, target, on: input == 0, turn, how });
                self.fire(op, 0);
            }
            "DisSeqAct_SetIgnoreDeath" => {
                // their deaths go unnoticed, by everyone or by the "Optional Ignorer"s: Lord Shaw's
                // in the duel the party allows, the guards' Corvo leaves in the Flooded District's
                // gatehouse, the weepers' at the Hound Pits. (Before, this kept them from dying:
                // Shaw's duel could not be won, nor the Hatters' hold on Thalia broken)
                let (targets, ignorers) = (self.read(op, "Target"), self.read(op, "Optional Ignorer"));
                self.ai_fx.push(crate::script_world::AiFx::IgnoreDeath { targets, ignorers });
                self.fire(op, 0);
            }
            "DisSeqAct_AIRingAlarm" => {
                let at = [self.read(op, "Optional Enemy Loc"), self.read(op, "Enemy")].concat();
                self.ai_fx.push(crate::script_world::AiFx::RingAlarm { targets: self.read(op, "Target"), at });
                self.fire(op, 0);
            }
            "DisSeqAct_RemoveAbstractItem" => {
                // a note or an invitation handed over
                if let Some(item) = self.ps(op, "m_pItemToRemove") {
                    self.effects.push(Effect::TakeItem(item));
                }
                self.fire(op, 0);
            }
            "DisSeqAct_AutoSave" => {
                // the save goes through (Out, then Accepted), unless Corvo is fighting: then
                // it is dropped (Denied), but for a mission's start or `m_bEvenInCombat` (as
                // roshan's r614/blink research decoded the original)
                let forced = self.pb(op, "m_bMissionStart").unwrap_or(false) || self.pb(op, "m_bEvenInCombat").unwrap_or(false);
                self.fire(op, 0);
                if self.in_combat && !forced {
                    self.fire_desc(op, "Denied");
                } else {
                    // (a mission's start: its own slot, `4 + m_MissionNumber` in the original's;
                    // unset, as the Prison's, its default 0)
                    let mission = self.pb(op, "m_bMissionStart").unwrap_or(false).then(|| self.pi(op, "m_MissionNumber").unwrap_or(0)).filter(|n| (0..9).contains(n));
                    self.effects.push(Effect::AutoSave(mission.map(|n| n as u8)));
                    self.fire(op, 1);
                }
            }
            "DisSeqAct_OpenCraftsmanStore" => {
                let tweak = self.ps(op, "m_pTweaks").unwrap_or_default();
                let tweak = tweak.rsplit('.').next().unwrap_or(&tweak).to_string();
                self.effects.push(Effect::Store(tweak, op));
                self.fire(op, 0);
            }
            "DisSeqAct_SetStoryFlag" => {
                let f = self.ps(op, "m_StoryFlag").unwrap_or_default();
                let cur = *self.flags.get(&f).unwrap_or(&false);
                self.flags.insert(
                    f,
                    match input {
                        0 => true,
                        1 => false,
                        _ => !cur,
                    },
                );
                self.fire(op, 0);
            }

            // ---------------------------------------------------- world
            "DisSeqAct_StartSpawn" => {
                let spawners: Vec<u32> = self
                    .read(op, "Target")
                    .into_iter()
                    .filter_map(|v| if let Val::Actor(a) = v { g.actors.get(a as usize).and_then(|a| a.spawner) } else { None })
                    .collect();
                self.ask_spawns(op, &spawners);
                self.fire(op, 0);
                self.latent.push(Latent::Spawn { op, left: 0.25, waiting: Some(spawners), came: [false; 2], asked: true });
            }
            "SeqAct_Destroy" => {
                for t in self.read(op, "Target") {
                    // (a task's marker goes with what it was on, till the scripts set it again: a
                    // captive freed in Daud's base leaves the level, and before, his marker went
                    // back to the place he was held at, no one there)
                    if let Val::Actor(a) = &t {
                        self.task_targets.retain(|_, v| v.0 != *a);
                        let left = &self.task_targets;
                        self.task_vanish.retain(|k, _| left.contains_key(k));
                    }
                    // a joint: what hung by it falls
                    if let Some(ka) = if let Val::Actor(a) = t { g.actors.get(a as usize) } else { None } {
                        if ka.class.starts_with("RB_") {
                            self.joints_broken.insert(ka.name.clone());
                        }
                        if let (Val::Actor(a), None) = (&t, ka.spawner) {
                            self.gone.insert(*a);
                        }
                        // (a volume gone collides with nothing more)
                        if ka.volume.is_some() {
                            if let Val::Actor(a) = t {
                                self.collision.insert(a, "COLLIDE_NoCollision".into());
                            }
                        }
                    }
                    self.effects.push(Effect::Destroy(t));
                }
                self.fire(op, 0);
            }
            "SeqAct_ToggleHidden" => {
                let h = match input {
                    0 => Some(true),
                    1 => Some(false),
                    _ => None,
                };
                for t in self.read(op, "Target") {
                    self.effects.push(Effect::Hide(t, h));
                }
                self.fire(op, 0);
            }
            "SeqAct_Teleport" => {
                let dest = self.read(op, "Destination").into_iter().find_map(|v| if let Val::Actor(a) = v { g.actors.get(a as usize) } else { None });
                if let Some(d) = dest {
                    for t in self.read(op, "Target") {
                        // (an actor that is no character: a trigger moved where it is used, as
                        // Brigmore's gallery painting's is once the lantern is taken)
                        if let Val::Actor(a) = t {
                            if g.actors.get(a as usize).is_some_and(|ka| ka.spawner.is_none()) {
                                self.moved.insert(a, Vec3::from(d.position));
                            }
                        }
                        // (turned as it is, unless told not to: `bUpdateRotation`)
                        let yaw = self.pb(op, "bUpdateRotation").unwrap_or(true).then_some(d.yaw);
                        self.effects.push(Effect::Teleport(t, Vec3::from(d.position), yaw));
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_Door" | "DisSeqAct_Lock" => {
                let cmd = if class == "DisSeqAct_Lock" {
                    if input == 0 { DoorCmd::Lock } else { DoorCmd::Unlock }
                } else {
                    match input {
                        0 => DoorCmd::Open(true),
                        1 => DoorCmd::Open(false),
                        2 => DoorCmd::Close,
                        3 => DoorCmd::Lock,
                        _ => DoorCmd::Unlock,
                    }
                };
                for t in self.read(op, "Target") {
                    // (usable objects lock too: chests, cabinets)
                    if let (Val::Actor(a), DoorCmd::Lock | DoorCmd::Unlock) = (&t, cmd) {
                        if self.g.actors.get(*a as usize).is_some_and(|ka| ka.usable.is_some()) {
                            self.usable_locks.push((*a, matches!(cmd, DoorCmd::Lock)));
                        } else if self.g.actors.get(*a as usize).is_some_and(|ka| ka.class == "DishonoredUsableObject") {
                            if matches!(cmd, DoorCmd::Lock) {
                                self.scripted_locked.insert(*a);
                            } else {
                                self.scripted_locked.remove(a);
                            }
                        }
                    }
                    // (a door that moves tells its scripts: the Prison cell's locks behind
                    // Corvo once closed)
                    if let Val::Actor(a) = t {
                        match cmd {
                            DoorCmd::Open(cw) => {
                                if self.door_open.insert(a, cw).is_none() {
                                    self.latent.push(Latent::DoorSwung { actor: a, opened: true, left: DOOR_SWING });
                                }
                            }
                            DoorCmd::Close => {
                                if self.door_open.remove(&a).is_some() {
                                    self.latent.push(Latent::DoorSwung { actor: a, opened: false, left: DOOR_SWING });
                                }
                            }
                            _ => {}
                        }
                    }
                    self.effects.push(Effect::Door(t, cmd));
                }
                self.fire(op, 0);
            }
            "SeqAct_ModifyHealth" => {
                let amount = self.read_f(op, "Amount", "Amount", 0.0);
                let heal = self.pb(op, "bHeal").unwrap_or(false);
                // (a sleep that harms nothing: Lizzy Stride put to sleep in her pillory)
                let sleep = !heal && self.ps(op, "DamageType").is_some_and(|d| d.ends_with("InstantSleep"));
                // (its damage told to the target's damage events as it is dealt, by its type and
                // its instigator, as UE3's `TakeDamage` does: one the scripts attach after it
                // doesn't hear it. Before, it was told a frame on, as Corvo's: Samuel, hurt by
                // a point as the Golden Cat's way back to the boat begins, then given the event
                // that kills him if Corvo hurts him, died at the dock and the mission stalled)
                let by_player = self.read(op, "Instigator").iter().any(|v| matches!(v, Val::Player));
                let class = self.ps(op, "DamageType").map(|d| d.rsplit('.').next().unwrap_or("").to_string()).unwrap_or_else(|| "DamageType".into());
                // (round its instigator, `bRadial`: none past its `Radius`, and with `bFalloff` less the
                // further off, evenly, our reading)
                let round = (self.pb(op, "bRadial") == Some(true))
                    .then(|| Some((self.read(op, "Instigator").iter().find_map(|v| self.position_of(v))?, self.pf(op, "Radius").filter(|r| *r > 0.0)? / 100.0)))
                    .flatten();
                let falloff = self.pb(op, "bFalloff") == Some(true);
                for t in self.read(op, "Target") {
                    let off = round.and_then(|(at, radius)| Some(self.position_of(&t)?.distance(at) / radius));
                    let amount = match off {
                        Some(k) if k >= 1.0 => continue,
                        Some(k) if falloff => amount * (1.0 - k),
                        _ => amount,
                    };
                    if let Val::Actor(a) = &t {
                        if let Some(s) = g.actors.get(*a as usize).and_then(|ka| ka.spawner).filter(|_| !heal && !sleep) {
                            // (the dead take none, as UE3's `Pawn.TakeDamage`: Billie Lurk's
                            // last blow in high chaos is dealt by her own damage event)
                            if self.npc_health.get(&s).is_some_and(|h| *h <= 0.0) {
                                continue;
                            }
                            self.scripted_hurt.insert(*a, self.time);
                            self.take_damage(*a, &class, amount, by_player);
                            let least = self.min_health.get(a).copied().unwrap_or(0.0);
                            if let Some(h) = self.npc_health.get_mut(&s) {
                                *h = (*h - amount).max(least.min(*h));
                            }
                        }
                    }
                    // a thing (a PA speaker): worn down, broken
                    if let Some(ka) = if let Val::Actor(a) = t { g.actors.get(a as usize) } else { None } {
                        if ka.spawner.is_none() && !ka.instances.is_empty() {
                            if !heal {
                                self.prop_damage.push((ka.instances.clone(), amount));
                            }
                            continue;
                        }
                    }
                    // (kept to what the scripts let it down to as it is dealt: the sleeping hounds
                    // are left at 1, by a limit lifted right after)
                    let least = if let Val::Actor(a) = &t { self.min_health.get(a).copied() } else { None };
                    self.effects.push(Effect::Damage(t, if heal { -amount } else { amount }, sleep, least));
                }
                self.fire(op, 0);
            }
            // a Wwise state set (the story packs' front ends: their sound's place)
            "SeqAct_AkSetState" => {
                if let (Some(group), Some(state)) = (self.ps(op, "StateGroup"), self.ps(op, "State")) {
                    self.wwise_states.push((group, state));
                }
                self.fire(op, 0);
            }
            "SeqAct_AkPostEvent" => {
                if let Some(ev) = self.ps(op, "Event") {
                    let targets = self.read(op, "Target");
                    if targets.is_empty() {
                        self.effects.push(Effect::Sound(ev.clone(), None));
                    }
                    for t in targets {
                        self.effects.push(Effect::Sound(ev.clone(), Some(t)));
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_RBConstraint" => {
                // a joint given nothing to bind (`ConstraintActor1` empty: the Tower's) lets go
                if !self.read(op, "ConstraintActor1").iter().any(|v| matches!(v, Val::Actor(_))) {
                    for t in self.read(op, "Targets") {
                        if let Some(ka) = if let Val::Actor(a) = t { g.actors.get(a as usize) } else { None } {
                            if ka.class.starts_with("RB_") {
                                self.joints_broken.insert(ka.name.clone());
                            }
                        }
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_EvalAchievement" => {
                if let Some(a) = self.ps(op, "m_Achievement") {
                    let reset = self.pb(op, "m_bResetStats").unwrap_or(false);
                    self.achievement_evals.push((a, reset));
                }
                self.fire(op, 0);
            }
            // ------------------------------------------------- Dunwall City Trials
            "DisSeqAct_DLC05_SendChallengeEvent" => {
                // (unset: the challenge's end, the enum's first)
                let ev = self.ps(op, "m_eEventToSend").unwrap_or_else(|| "ECE_Challenge_End".into());
                self.challenge_fx.push(crate::challenge::ChallengeFx::Event(ev));
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_StreamLevels" => {
                let names: Vec<String> = match self.prop(op, "Levels") {
                    Some(KVal::List(l)) => l.iter().filter_map(|v| if let KVal::Str(s) = v { Some(s.clone()) } else { None }).collect(),
                    _ => Vec::new(),
                };
                for n in names {
                    if input == 0 {
                        self.load_level(&n);
                    } else {
                        self.unload_level(&n);
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_Timer" => {
                // Start, Stop, Add Modifier, Pause, Resume -> Started, Stopped, (Completed), Paused, Resumed
                let modifier = self.read(op, "Modifier").iter().find_map(|v| v.as_f32()).unwrap_or(0.0);
                let p = crate::challenge::TimerParams {
                    // (its start linked, or set: Chain Kill's `fCountdownTime`)
                    initial: self.read_f(op, "m_fInitialTime", "m_fInitialTime", 0.0),
                    target: self.pb(op, "m_bUseTargetTime").unwrap_or(false).then(|| self.pf(op, "m_fTargetTime").unwrap_or(0.0)),
                    increment: self.pb(op, "m_bIncrement").unwrap_or(true),
                    reset_on_stop: self.pb(op, "m_bResetOnStop").unwrap_or(false),
                    reset_on_kill: self.pb(op, "m_bAutoResetOnKill").unwrap_or(false),
                    kind: self.ps(op, "m_TimerType").unwrap_or_else(|| "DDHT_DefaultTimer".into()),
                };
                self.challenge_fx.push(crate::challenge::ChallengeFx::Timer { op, input, params: p, modifier });
                match input {
                    0 => self.fire(op, 0),
                    1 => self.fire(op, 1),
                    3 => self.fire(op, 3),
                    4 => self.fire(op, 4),
                    _ => {}
                }
            }
            "DisSeqAct_DLC05_SetScoringRules" => {
                if let Some(t) = self.ps(op, "m_pRuleSetTweak") {
                    self.challenge_fx.push(crate::challenge::ChallengeFx::Rules(t));
                }
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_TriggerCustomScoringRule" => {
                if let Some(r) = self.ps(op, "m_RuleToTrigger") {
                    self.challenge_fx.push(crate::challenge::ChallengeFx::CustomRule(r));
                }
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_ShowHUDItem" => {
                // Show, Hide, Reset -> Shown, Hidden, Reset
                let item = self.ps(op, "m_Item").or_else(|| self.ps(op, "m_LinkSetup")).unwrap_or_default();
                let initial = self.read(op, "Initial Count").iter().find_map(|v| v.as_f32()).map(|f| f as i32);
                let max = self.pi(op, "m_MaxValue");
                self.challenge_fx.push(crate::challenge::ChallengeFx::HudItem { item, input, initial, max });
                self.fire(op, (input as usize).min(2));
            }
            "DisSeqAct_DLC05_ShowWaveNumber" => {
                let number = self.read(op, "Number").iter().find_map(|v| v.as_f32()).map(|f| f as i32);
                let text = self.ps(op, "m_CustomText").filter(|t| !t.is_empty());
                self.challenge_fx.push(crate::challenge::ChallengeFx::Wave { number, text });
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_ShowCountdown" => {
                // Out now; Finished once the count is down (`challenge.rs`)
                let go = self.pb(op, "m_bShowGO").unwrap_or(true);
                self.challenge_fx.push(crate::challenge::ChallengeFx::Countdown { op, go });
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_ShowPhaseResults" => {
                // (latent: "Out" once the player goes on, `DLC05_GoToNextPhase`)
                let n = |s: &Self, d: &str| s.read(op, d).iter().find_map(|v| v.as_f32()).unwrap_or(0.0) as i32;
                let fx = crate::challenge::ChallengeFx::PhaseResults {
                    op,
                    name: self.ps(op, "m_PhaseName").unwrap_or_default(),
                    last: self.pb(op, "m_bWasLastPhase").unwrap_or(false),
                    show_possible: self.pb(op, "m_bShowPossibleKills").unwrap_or(true),
                    bonus_next: self.read(op, "Bonus Phase Next").iter().any(|v| matches!(v, Val::Bool(true)) || matches!(v, Val::Int(i) if *i != 0)),
                    possible: n(self, "Possible Kills"),
                    required: n(self, "Required Kills").max(n(self, "m_RequiredKills")),
                    effective: n(self, "Effective Kills"),
                };
                self.challenge_fx.push(fx);
            }
            "DisSeqAct_DLC05_ShowEquipmentUnlock" => {
                let list = std::mem::take(&mut self.grants);
                self.challenge_fx.push(crate::challenge::ChallengeFx::EquipmentUnlock(list));
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_SetDifficulty" => {
                self.challenge_fx.push(crate::challenge::ChallengeFx::Difficulty(self.ps(op, "m_Difficulty").unwrap_or_else(|| "EDifficulty_Normal".into())));
                self.fire(op, 0);
            }
            "DisSeqCond_DLC05_IsExpertMode" => {
                // Normal, Expert
                self.fire(op, self.expert as usize);
            }
            "DisSeqAct_DLC05_PlayerResurrect" => {
                self.challenge_fx.push(crate::challenge::ChallengeFx::Resurrect);
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_Heal" => {
                let pct = self.read(op, "m_MaxHealthPercentage").iter().find_map(|v| v.as_f32()).or_else(|| self.pi(op, "m_MaxHealthPercentage").map(|i| i as f32)).unwrap_or(100.0);
                self.challenge_fx.push(crate::challenge::ChallengeFx::Heal(pct));
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_InfiniteAmmo" => {
                // Enable, Disable -> Enabled, Disabled
                self.challenge_fx.push(crate::challenge::ChallengeFx::InfiniteAmmo(input == 0));
                self.fire(op, (input as usize).min(1));
            }
            "DisSeqAct_DLC05_DollCollected" => {
                self.doll_found = true;
                self.challenge_fx.push(crate::challenge::ChallengeFx::Doll);
                self.fire(op, 0);
            }
            "DisSeqCond_DLC05_IsDollAlreadyCollected" => {
                // No, Yes
                self.fire(op, self.doll_found as usize);
            }
            "DisSeqAct_DLC05_UnlockAchievement" => {
                // eDLC05Achievement_TimeManager -> eAchievement_DLC05_TimeManager
                if let Some(a) = self.ps(op, "m_Achievement") {
                    let name = format!("eAchievement_DLC05_{}", a.trim_start_matches("eDLC05Achievement_"));
                    self.achievement_evals.push((name, false));
                }
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_Teleport" => {
                // Success, Fail
                let dest = self.read(op, "Destination").into_iter().find_map(|v| if let Val::Actor(a) = v { g.actors.get(a as usize) } else { None });
                match dest {
                    Some(d) => {
                        let targets = self.read(op, "Target");
                        let targets = if targets.is_empty() { vec![Val::Player] } else { targets };
                        for t in targets {
                            let yaw = self.pb(op, "m_bUpdateRotation").unwrap_or(true).then_some(d.yaw);
                            self.effects.push(Effect::Teleport(t, Vec3::from(d.position), yaw));
                        }
                        self.fire(op, 0);
                    }
                    None => self.fire(op, 1),
                }
            }
            "DisSeqAct_DLC05_NpcWave" => {
                // Add Npc: a moment of slowed time on the newcomers (`m_fWorldTimeDilation` for
                // `m_fDuration`); Stop BendTime
                if input == 0 {
                    self.fire(op, 0);
                    let dur = self.pf(op, "m_fDuration").unwrap_or(2.0);
                    let own = self.pf(op, "m_fPlayerTimeDilation").unwrap_or(1.0);
                    self.bend_time.push((Some((self.pf(op, "m_fWorldTimeDilation").unwrap_or(0.2), own, false)), self.pf(op, "m_fTransitionDuration").unwrap_or(0.0)));
                    self.challenge_fx.push(crate::challenge::ChallengeFx::WaveBendTime { op, secs: dur });
                    self.fire(op, 1);
                } else {
                    self.bend_time.push((None, 0.3));
                    self.fire(op, 2);
                }
            }
            "SeqAct_DrawText" => {
                // Show, Hide
                let text = self.read(op, "String").into_iter().find_map(|v| if let Val::Str(s) = v { Some(s) } else { None });
                self.challenge_fx.push(crate::challenge::ChallengeFx::Text(if input == 0 { text.or_else(|| self.ps(op, "DrawText")) } else { None }));
                self.fire(op, 0);
            }
            "SeqAct_ConvertToString" => {
                let parts: Vec<String> = self
                    .read(op, "Inputs")
                    .into_iter()
                    .map(|v| match v {
                        Val::Str(s) => s,
                        Val::Int(i) => i.to_string(),
                        Val::Float(f) => format!("{f}"),
                        Val::Bool(b) => b.to_string(),
                        _ => String::new(),
                    })
                    .collect();
                let sep = self.ps(op, "VarSeparator").unwrap_or_default();
                self.write(op, "Output", Val::Str(parts.join(&sep)));
                self.fire(op, 0);
            }
            "SeqAct_GetVectorComponents" => {
                if let Some(Val::Vec3(v)) = self.read(op, "Input Vector").into_iter().next() {
                    self.write(op, "X", Val::Float(v[0]));
                    self.write(op, "Y", Val::Float(v[1]));
                    self.write(op, "Z", Val::Float(v[2]));
                }
                self.fire(op, 0);
            }
            // The Knife of Dunwall's vector sums (the Brigmore intro's heading to an object)
            "DisDLC06SeqAct_VectorAdd" | "DisDLC06SeqAct_VectorSubtract" | "DisDLC06SeqAct_VectorNormalize" => {
                let vec = |s: &Self, d: &str| s.read(op, d).into_iter().find_map(|v| if let Val::Vec3(p) = v { Some(Vec3::from(p)) } else { None });
                let r = match class.as_str() {
                    "DisDLC06SeqAct_VectorAdd" => vec(self, "A").zip(vec(self, "B")).map(|(a, b)| a + b),
                    "DisDLC06SeqAct_VectorSubtract" => vec(self, "A").zip(vec(self, "B")).map(|(a, b)| a - b),
                    _ => vec(self, "Vector").map(|v| v.normalize_or_zero()),
                };
                if let Some(r) = r {
                    self.write(op, "Result", Val::Vec3(r.to_array()));
                }
                self.fire(op, 0);
            }
            // The Brigmore Witches' checks of what Daud carries over: an upgrade bought, an item
            // held ("Has ...", else "Does Not Have ...")
            "DisDLC07SeqAct_CheckPlayerUpgrade" => {
                let want = self.ps(op, "m_pUpgrade").unwrap_or_default();
                let short = want.rsplit('.').next().unwrap_or(&want).to_ascii_lowercase();
                let has = self.player_upgrades.iter().any(|u| u.rsplit('.').next().unwrap_or(u).eq_ignore_ascii_case(&short));
                self.fire(op, if has { 0 } else { 1 });
            }
            "DisDLC07SeqAct_CheckPlayerInventoryItem" => {
                let want = self.ps(op, "m_pInventoryItem").unwrap_or_default();
                let short = want.rsplit('.').next().unwrap_or(&want).to_ascii_lowercase();
                let has = self.item_counts.iter().any(|(k, n)| *n > 0 && k.rsplit('.').next().unwrap_or(k).eq_ignore_ascii_case(&short));
                self.fire(op, if has { 0 } else { 1 });
            }
            // something for Daud to slip into a character's pocket (The Knife of Dunwall's forged
            // document for Timsh): from behind, unseen, as a pickpocket's theft
            "DisDLC06SeqAct_NPCAddPutPocketInteraction" => {
                let text = self.ps(op, "put_text").unwrap_or_else(|| "`GBA_Use` Plant".into());
                for v in self.read(op, "NPC(s)") {
                    if let Some(s) = if let Val::Actor(a) = v { g.actors.get(a as usize).and_then(|a| a.spawner) } else { None } {
                        if !self.put_pockets.iter().any(|p| p.0 == s) {
                            self.put_pockets.push((s, text.clone()));
                        }
                    }
                }
                self.fire(op, 0);
            }
            // The Brigmore Witches taking up Daud as The Knife of Dunwall left him (its end's
            // save): "Low Chaos Imported" / "High Chaos Imported", else "Nothing Imported" (none,
            // or the intro's first look, `m_bSkipImporting`)
            "DisDLC07SeqAct_ImportTransitionPlayerData" => {
                let found = (!self.pb(op, "m_bSkipImporting").unwrap_or(false)).then(crate::save::read_transition).flatten();
                match found {
                    Some(t) => {
                        self.transition_in = Some(Box::new(t.stats));
                        self.fire(op, if t.high_chaos { 2 } else { 1 });
                    }
                    None => self.fire(op, 0),
                }
            }
            "DisDLC06SeqAct_NPCSetHeadMesh" => {
                let i = self.pi(op, "m_HeadMeshIndex").unwrap_or(0).max(0) as usize;
                for v in self.read(op, "NPC(s)") {
                    if let Some(s) = if let Val::Actor(a) = v { g.actors.get(a as usize).and_then(|a| a.spawner) } else { None } {
                        self.head_meshes.push((s, i));
                    }
                }
                self.fire(op, 0);
            }
            "DisDLC07SeqAct_SetPlayerArmsMesh" => {
                self.arms_mesh = self.ps(op, "m_pPlayerArmsMesh");
                self.fire(op, 0);
            }
            "DisDLC07SeqAct_ToggleSaving" => {
                self.saving_off = input == 1;
                self.fire(op, 0);
            }
            "DisDLC07SeqAct_ClearTutorials" => {
                self.clear_tutorials = true;
                self.fire(op, 0);
            }
            "DisSeqAct_CameraShake" => {
                let f = self.pf(op, "m_fShakeForce").unwrap_or(200.0);
                self.shakes.push(f);
                self.fire(op, 0);
            }
            // characters Pull can't take (Enable) or can again (Disable)
            "DisDLC07SeqAct_SetPullOverride" => {
                for v in self.read(op, "Target") {
                    if let Some(s) = if let Val::Actor(a) = v { self.g.actors.get(a as usize).and_then(|a| a.spawner) } else { None } {
                        if input == 0 {
                            self.pull_blocked.insert(s);
                        } else {
                            self.pull_blocked.remove(&s);
                        }
                    }
                }
                self.fire(op, 0);
            }
            // the player's controls off (Turn Off), back on (Turn On), or the other way
            "SeqAct_ToggleInput" => {
                self.input_off = match input {
                    0 => false,
                    1 => true,
                    _ => !self.input_off,
                };
                self.fire(op, 0);
            }
            // a story's end: saved ("Save Finished" for the chaos it ended in), then once its
            // credits are over, the main menu
            "DisDLC06SeqAct_EndDLC06" => {
                self.story_end = true;
                self.transition_out = Some(input == 1);
                self.fire(op, input.min(1) as usize);
            }
            "DisDLC07SeqAct_EndDLC07" => {
                self.story_end = true;
                self.fire(op, 0);
            }
            "SeqAct_SetVectorComponents" => {
                let c = |s: &Self, d: &str| s.read(op, d).iter().find_map(|v| v.as_f32());
                let mut v = match self.read(op, "Output Vector").into_iter().next() {
                    Some(Val::Vec3(v)) => v,
                    _ => [0.0; 3],
                };
                for (k, d) in ["X", "Y", "Z"].iter().enumerate() {
                    if let Some(x) = c(self, d) {
                        v[k] = x;
                    }
                }
                self.write(op, "Output Vector", Val::Vec3(v));
                self.fire(op, 0);
            }
            "SeqCond_SwitchClass" => {
                // the first output whose class the object is (`IsA`: a grenade's damage is an
                // explosion's), else "Default"; Corvo is his pawn's class, an actor its own
                let class_of = self.read(op, "Object").into_iter().find_map(|v| match v {
                    Val::Str(s) => Some(s),
                    Val::Player => Some("DishonoredPlayerPawn".to_string()),
                    Val::Actor(a) => g.actors.get(a as usize).map(|x| x.class.clone()),
                    _ => None,
                }).unwrap_or_default();
                let cls = class_of.rsplit('.').next().unwrap_or(&class_of).to_string();
                let out = opd.outputs.iter().position(|o| o.desc != "Default" && (o.desc.eq_ignore_ascii_case(&cls) || crate::worlddamage::is_a(&cls, &o.desc)));
                let out = out.or_else(|| self.output_index(op, "Default")).unwrap_or(0);
                self.fire(op, out);
            }
            "DisSeqAct_DLC05_GetDeathInfo" => {
                // how the dead one (Target) died: the type of its last blow ("Damage Type"), who
                // dealt it ("Instigator": Corvo, or none for the world's), and what ("Damage
                // Causing Actor": his pawn for his own hand's, else the missile or the device);
                // none known, Error. (Before, it was never known: the trials' kill scoring by
                // cause, Chain Kill's and Bend Time Massacre's, never ran.)
                let blow = self.read(op, "Target").into_iter().find_map(|v| if let Val::Actor(a) = v { self.last_blow.get(&a).cloned() } else { None });
                match blow {
                    Some((kind, by_player, own_hand)) => {
                        self.write(op, "Damage Type", Val::Str(kind));
                        if by_player {
                            self.write(op, "Instigator", Val::Player);
                        }
                        self.write(op, "Damage Causing Actor", if own_hand { Val::Player } else { Val::Str("Actor".into()) });
                        self.fire(op, 0);
                    }
                    None => self.fire(op, 1),
                }
            }
            "SeqAct_AkStopAll" => {
                self.challenge_fx.push(crate::challenge::ChallengeFx::StopAllSounds);
                self.fire(op, 0);
            }
            "ArkSeqAct_ChangePylonConnection" => {
                // (Connect, Disconnect)
                for v in self.read(op, "Target") {
                    if let Some(a) = if let Val::Actor(a) = v { g.actors.get(a as usize) } else { None } {
                        self.pylon_links.push((a.name.clone(), input == 0));
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_RefillWhaleOilBattery" => {
                let pct = self.pf(op, "m_PercentageCharge").unwrap_or(100.0);
                let insts: Vec<u32> = self.read(op, "Battery").iter().filter_map(|v| if let Val::Actor(a) = v { g.actors.get(*a as usize) } else { None }).flat_map(|a| a.instances.iter().copied()).collect();
                self.tank_refills.push((insts, pct));
                self.fire(op, 0);
            }
            "DisSeqAct_SetAudioOcclusion" => {
                // (a door shut or opened: its doorway muffles what passes)
                let names: Vec<String> = self.read(op, "Target").iter().filter_map(|v| if let Val::Actor(a) = v { g.actors.get(*a as usize).map(|a| a.name.clone()) } else { None }).collect();
                let player = self.read(op, "Occlusion For Player").iter().find_map(|v| v.as_f32()).unwrap_or(0.0);
                let ai = self.read(op, "Occlusion For AI").iter().find_map(|v| v.as_f32()).unwrap_or(0.0);
                self.portal_occlusion.push((names, player, ai));
                self.fire(op, 0);
            }
            "SeqAct_AkStartAmbientSound" => {
                // (Start All, Stop All, Start Target(s), Stop Target(s))
                for t in self.read(op, "Target") {
                    self.effects.push(Effect::Ambient(t, input % 2 == 0));
                }
                self.fire(op, 0);
            }
            "SeqAct_ControlGameMovie" => {
                // play (0) / stop (1): the movie's length in black (its cooked Bink header),
                // then "Movie Completed" (the Tower's title card, then the Prison)
                if input == 0 {
                    let secs = self.pf(op, "movie_secs").unwrap_or(2.0).min(600.0);
                    self.effects.push(Effect::Fade { to: 1.0, time: 0.2, color: [0.0; 3], keep: true });
                    self.effects.push(Effect::Movie(self.ps(op, "MovieName")));
                    self.latent.push(Latent::After { op, out: 1, left: secs });
                } else {
                    self.effects.push(Effect::Movie(None));
                }
                self.fire(op, 0);
            }
            "SeqAct_CameraFade" => {
                // Dishonored's fade: towards FadeOpacity (default black) over FadeTime
                let to = match self.prop(op, "FadeAlpha") {
                    Some(KVal::List(l)) if l.len() == 2 => match l[1] {
                        KVal::Float(x) => x,
                        _ => 1.0,
                    },
                    _ => self.pf(op, "FadeOpacity").unwrap_or(1.0),
                };
                // (its time linked, as the Mystery Man's rat holes have it, or its own)
                let time = self.read_f(op, "FadeTime", "FadeTime", 1.0);
                // (`FadeColor`: white into the Void, pale back from a shrine's; gone at its end,
                // unless it's to stay, `bPersistFade`)
                let color = match self.prop(op, "FadeColor") {
                    Some(KVal::List(l)) => [0, 1, 2].map(|i| if let Some(KVal::Float(x)) = l.get(i) { *x } else { 0.0 }),
                    _ => [0.0; 3],
                };
                self.effects.push(Effect::Fade { to, time, color, keep: self.pb(op, "bPersistFade").unwrap_or(true) });
                self.fire(op, 0);
                self.latent.push(Latent::After { op, out: 1, left: time });
            }
            "DisSeqAct_ShowLocationDiscovery" => {
                if let Some(n) = self.ps(op, "m_LocationName") {
                    let silent = self.pb(op, "m_bNoSound") == Some(true);
                    self.effects.push(Effect::Location(n, silent));
                }
                self.fire(op, 0);
            }
            "DisSeqAct_AttachPickup" => {
                let targets = self.read(op, "Target");
                let items = self.read(op, "Pickup");
                self.attach_pickups.push((targets, items, input == 0));
                self.fire(op, 0);
            }
            "SeqAct_SetPhysics" => {
                let targets = self.read(op, "Target");
                let mode = self.ps(op, "newPhysics").unwrap_or_else(|| "PHYS_None".into());
                self.set_physics.push((targets, mode));
                self.fire(op, 0);
            }
            "DisSeqAct_OverridePossess" => {
                // override (0) / clear (1)
                let targets = self.read(op, "Target");
                let exit = self.read(op, "Exit Point").iter().find_map(|v| self.pos_of(v));
                self.possess_overrides.push((targets, (input == 0).then_some(op), exit));
                self.fire(op, 0);
            }
            "DisSeqAct_SetRainEmitter" => {
                // (its "Rain Start" / "Rain Stop" come from the world as Corvo walks in and out)
                let target = self.read(op, "Target");
                let drops = self.pi(op, "m_NumRainDrops").unwrap_or(15).max(1) as u32;
                let delay = self.pf(op, "m_fRainStartDelay").unwrap_or(1.0);
                self.rain = Some((op, target, drops, delay));
            }
            "DisSeqAct_ToggleTutorial" => {
                // the trackers it names (`m_AffectedTutorials`: `eTutorialTracker_Block`...):
                // enable (0), disable (1), toggle (2)
                let mask = match self.prop(op, "m_AffectedTutorials") {
                    Some(KVal::List(l)) => l
                        .iter()
                        .filter_map(|v| if let KVal::Str(s) = v { crate::tutorials::TRACKERS.iter().position(|t| s.trim_start_matches("eTutorialTracker_") == *t) } else { None })
                        .fold(0u8, |m, i| m | 1 << i),
                    _ => 0,
                };
                let off = &mut self.switches.trackers_off;
                *off = match input {
                    0 => *off & !mask,
                    1 => *off | mask,
                    _ => *off ^ mask,
                };
                if std::env::var("DH_TUTORIAL_LOG").is_ok() {
                    info!("tutorial: trackers {mask:#04x} {} (off {:#04x})", ["on", "off", "toggled"][input.min(2) as usize], *off);
                }
                self.fire(op, 0);
            }
            "DisSeqAct_ShowTargetNotification" => {
                // the HUD's target card (`TargetNotification`): who, the portrait, and what became
                // of them (`EDisChapterTargetState`: assassinated, neutralized, rescued, spared;
                // "active" shows nothing)
                if input == 0 {
                    let state = self.ps(op, "m_TargetNotification").unwrap_or_else(|| "DTSN_TargetEliminated".into());
                    let kind = ["DTSN_TargetEliminated", "DTSN_TargetNeutralized", "DTSN_TargetRescued", "DTSN_TargetSpared"].iter().position(|s| *s == state);
                    if let Some(kind) = kind {
                        let fate = crate::targetcard::Fate { name: self.ps(op, "target_name").unwrap_or_default(), portrait: self.ps(op, "target_portrait").unwrap_or_default(), kind: kind as u8 };
                        self.effects.push(Effect::TargetCard(fate));
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_SetTutorialMessage" | "DisSeqAct_ShowHUDMessage" => {
                let text = g.ops[op as usize].props.iter().find_map(|(k, v)| match v {
                    KVal::Str(s) if k.contains("Message") || k.contains("Text") => Some(clean_text(s)),
                    _ => None,
                });
                // (or a string linked to it)
                let linked = ["m_TutorialMessage", "m_Message"].into_iter().flat_map(|d| self.read(op, d)).find_map(|v| if let Val::Str(s) = v { Some(clean_text(&s)).filter(|s| !s.is_empty()) } else { None });
                // (the pad's own words with a pad in hand)
                let own = match self.ps(op, "m_TutorialMessage") {
                    Some(m) => {
                        let pad = self.ps(op, "m_TutorialMessage_Gamepad").filter(|m| !m.is_empty() && crate::pad::using());
                        Some(clean_text(&pad.unwrap_or(m)))
                    }
                    None => text,
                };
                if let Some(t) = linked.or(own) {
                    if class == "DisSeqAct_SetTutorialMessage" {
                        // shown (0) for its `m_fDuration` on screen, unset: until hidden (1), as
                        // the HUD's tutorial stack keeps it (by the op's `m_TutorialID`)
                        // (both at once, as a gate's one output drives them: shown if it isn't
                        // up, hidden if it is, as the exe's activation sees the two impulses)
                        match input {
                            // (one to be shown once, `m_bShowOnce`, seen already: not again)
                            0 if self.tutorials_seen.contains(&op) => {}
                            0 if !self.tutorials_up.get(&op).is_some_and(|up| self.time < up.1) => {
                                if self.pb(op, "m_bShowOnce") == Some(true) {
                                    self.tutorials_seen.insert(op);
                                }
                                let secs = self.pf(op, "m_fDuration").filter(|d| *d > 0.0).unwrap_or(f32::INFINITY);
                                self.effects.push(Effect::Tutorial(t, secs, self.pb(op, "m_bForceDisplay").unwrap_or(false)));
                                self.tutorials_up.insert(op, (self.time, self.time + secs));
                            }
                            1 if self.tutorials_up.get(&op).is_some_and(|up| up.0 != self.time) => {
                                self.effects.push(Effect::HideTutorial(t));
                                self.tutorials_up.remove(&op);
                            }
                            _ => {}
                        }
                    } else if input == 0 {
                        self.effects.push(Effect::Message(t));
                    }
                }
                self.fire(op, 0);
            }

            // ---------------------------------------------------- objectives
            "DisSeqAct_AddObjective" => {
                for v in self.read(op, "Objective") {
                    if let Val::Str(path) = v {
                        if !self.objectives.contains(&path) {
                            let mut registered = Vec::new();
                            if let Some(o) = g.objectives.iter().find(|o| o.path == path) {
                                // (each in the state it starts in, `m_InitialState`: Coldridge's
                                // "Learn Lizzy Stride's location" waits inactive till the prison
                                // is entered, its script asking for that before it shows it)
                                for t in &o.tasks {
                                    if !self.tasks.contains_key(&t.path) {
                                        let s = task_state(t.initial.as_deref()).unwrap_or(TaskState::Active);
                                        self.tasks.insert(t.path.clone(), (s, t.hidden));
                                        registered.push((t.path.clone(), s));
                                    }
                                }
                                // (its tasks to do, shown one after another)
                                let tasks = o.tasks.iter().filter(|t| self.tasks.get(&t.path).is_some_and(|s| s.0 == TaskState::Active && !s.1)).map(|t| (t.text.clone(), crate::objnotify::ObjState::Added)).collect();
                                self.effects.push(Effect::Objective(crate::objnotify::ObjectiveNotice { name: o.text.clone(), state: crate::objnotify::ObjState::Added, tasks }));
                            }
                            self.objectives.push(path.clone());
                            self.tasks.insert(path, (TaskState::Active, false));
                            // (its tasks registered, those under way told so: the objective
                            // manager's registration raises their state's change, as roshan's
                            // r614/blink research found (`TaskStateChanged`, 0x00AC6300). The
                            // Loyalists' "Find Callista" sets its marker on hearing it, the egg
                            // thief's "Get inside the mansion" its briefing)
                            for (t, s) in registered {
                                if s == TaskState::Active {
                                    self.task_state_changed(&t, s);
                                }
                            }
                        }
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_CompleteObjective" | "DisSeqAct_FailObjective" | "DisSeqAct_RemoveObjective" => {
                for v in self.read(op, "Objective") {
                    if let Val::Str(path) = v {
                        if class.contains("Remove") {
                            self.objectives.retain(|o| *o != path);
                        } else {
                            let s = if class.contains("Complete") { TaskState::Completed } else { TaskState::Failed };
                            self.end_objective(&path, s);
                        }
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_UpdateTaskTarget" => {
                let target = self.read_or_own(op, "Target", "m_pTargetActor").into_iter().find_map(|v| if let Val::Actor(a) = v { Some(a) } else { None });
                let label = self.ps(op, "m_TargetName").unwrap_or_default();
                // (a task can have several: the three walkway keys; the others are `path#index`)
                let index = self.pi(op, "m_TargetIndex").unwrap_or(0);
                let vanish = match self.ps(op, "m_MarkerVanishPreset").as_deref() {
                    Some("DTTVP_VeryClose") => 1,
                    Some("DTTVP_Never") => 2,
                    _ => 0,
                };
                let only_active = self.pb(op, "m_bOnlyOnTasksInActiveObjectives").unwrap_or(true);
                for v in self.read(op, "Task") {
                    let Val::Str(path) = v else { continue };
                    if only_active && self.task_objective(&path).is_some_and(|(_, on)| !on) {
                        continue;
                    }
                    let key = if index > 0 { format!("{path}#{index}") } else { path };
                    let set = match (input, target) {
                        (0, Some(a)) => Some(a),
                        (2, Some(a)) if !self.task_targets.contains_key(&key) => Some(a),
                        (2, Some(_)) => continue,
                        _ => None,
                    };
                    match set {
                        Some(a) => {
                            self.task_targets.insert(key.clone(), (a, label.clone()));
                            if vanish > 0 {
                                self.task_vanish.insert(key, vanish);
                            } else {
                                self.task_vanish.remove(&key);
                            }
                        }
                        None => {
                            self.task_targets.remove(&key);
                            self.task_vanish.remove(&key);
                        }
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_SetTaskState" | "DisSeqAct_SetTaskHidden" => {
                // (none set: the class's, `DTS_Inactive`, the enum's first, as roshan's r614/blink
                // research found; the scripts use it to retire a task)
                let state = task_state(self.ps(op, "m_TaskState").as_deref()).unwrap_or(TaskState::Inactive);
                // (by the class, only tasks of objectives given and under way, and told on the
                // HUD: `m_bOnlyOnTasksInActiveObjectives`, `m_bShowHUDNotification`; The Brigmore
                // Witches' opening completes a task of an objective not yet given only by turning
                // the first off)
                let only_active = self.pb(op, "m_bOnlyOnTasksInActiveObjectives").unwrap_or(true);
                let notify = self.pb(op, "m_bShowHUDNotification").unwrap_or(true);
                for v in self.read(op, "Task") {
                    let Val::Str(path) = v else { continue };
                    if only_active && self.task_objective(&path).is_some_and(|(_, on)| !on) {
                        continue;
                    }
                    let own_hidden = g.objectives.iter().flat_map(|o| o.tasks.iter()).find(|t| t.path == path).is_some_and(|t| t.hidden);
                    if class == "DisSeqAct_SetTaskHidden" {
                        let hide = self.pb(op, "m_bHidden").unwrap_or(input == 0);
                        let e = self.tasks.entry(path.clone()).or_insert((TaskState::Active, hide));
                        let shown = e.1 && !hide && e.0 == TaskState::Active;
                        e.1 = hide;
                        // a task coming out: the objective updated
                        if shown && notify {
                            if let Some((o, t)) = g.objectives.iter().find_map(|o| o.tasks.iter().find(|t| t.path == path).map(|t| (o, t))) {
                                if self.objectives.contains(&o.path) {
                                    self.effects.push(Effect::Objective(crate::objnotify::ObjectiveNotice { name: o.text.clone(), state: crate::objnotify::ObjState::Updated, tasks: vec![(t.text.clone(), crate::objnotify::ObjState::Added)] }));
                                }
                            }
                        }
                        continue;
                    }
                    // (its state alone: whether it is shown is the hiding action's)
                    let (prev, hidden) = match self.tasks.get(&path) {
                        Some(t) => (Some(t.0), t.1),
                        None => (None, own_hidden),
                    };
                    self.tasks.insert(path.clone(), (state, hidden));
                    if prev != Some(state) {
                        // the objective updated with the task (one shown, not hidden)
                        let ev = match state {
                            TaskState::Completed => Some(crate::objnotify::ObjState::Completed),
                            TaskState::Failed => Some(crate::objnotify::ObjState::Failed),
                            TaskState::Active if prev.is_some_and(|p| p == TaskState::Inactive) => Some(crate::objnotify::ObjState::Added),
                            _ => None,
                        };
                        if let Some(ev) = ev.filter(|_| notify && !hidden) {
                            if let Some((o, t)) = g.objectives.iter().find_map(|o| o.tasks.iter().find(|t| t.path == path).map(|t| (o, t))) {
                                if self.objectives.contains(&o.path) {
                                    self.effects.push(Effect::Objective(crate::objnotify::ObjectiveNotice { name: o.text.clone(), state: crate::objnotify::ObjState::Updated, tasks: vec![(t.text.clone(), ev)] }));
                                }
                            }
                        }
                        self.task_state_changed(&path, state);
                        // (its objective done with its last task: `m_bCompleteWhenAllTasksComplete`,
                        // the class's way, unless the objective turns it off)
                        if state == TaskState::Completed {
                            let done = self.task_objective(&path).filter(|(o, on)| *on && !o.manual && o.tasks.iter().all(|t| self.tasks.get(&t.path).is_some_and(|s| s.0 == TaskState::Completed))).map(|(o, _)| o.path.clone());
                            if let Some(o) = done {
                                if self.trace {
                                    info!("kismet: objective {o} done with its tasks");
                                }
                                self.end_objective(&o, TaskState::Completed);
                            }
                        }
                    }
                }
                self.fire(op, 0);
            }

            // ---------------------------------------------------- timed
            // ------------------------------------------------ Dunwall City Trials' world actions
            "DisSeqAct_CleanupBodies" => {
                self.effects.push(Effect::CleanupBodies);
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_SetStoryGroup" => {
                if let Some(group) = self.ps(op, "m_pStoryGroup") {
                    for t in self.read(op, "Target") {
                        self.effects.push(Effect::StoryGroup(t, group.clone()));
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_AddAttributeModifier" | "DisSeqAct_RemoveAttributeModifier" => {
                if let Some(attr) = self.ps(op, "m_AttributeName") {
                    let v = (class == "DisSeqAct_AddAttributeModifier").then(|| self.pf(op, "m_fModifierValue").unwrap_or(0.0));
                    self.effects.push(Effect::AttrMod(attr, v));
                }
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_DarkVision" => {
                // Enable, Disable -> Enabled, Disabled
                let on = input == 0;
                self.effects.push(Effect::DarkVision(on.then(|| self.pf(op, "m_fDuration").unwrap_or(15.0))));
                self.fire(op, if on { 0 } else { 1 });
            }
            "DisSeqAct_DLC05_PlayerBusted" => {
                // Start, Stop -> Started, Stopped; "Busted" each time Corvo is seen
                if input == 0 {
                    self.busted = Some(op);
                    self.fire(op, 0);
                } else {
                    self.busted = None;
                    self.fire(op, 1);
                }
            }
            "DisSeqAct_DLC05_MarkerControl" => {
                // Set, Clear, Toggle -> OnSet, OnClear, OnToggle
                for t in self.read(op, "Target") {
                    if let Val::Actor(a) = t {
                        match input {
                            0 => {
                                self.dlc_markers.insert(a);
                            }
                            1 => {
                                self.dlc_markers.remove(&a);
                            }
                            _ => {
                                if !self.dlc_markers.remove(&a) {
                                    self.dlc_markers.insert(a);
                                }
                            }
                        }
                    }
                }
                self.fire(op, (input as usize).min(2));
            }
            "DisSeqAct_DLC05_GetAmmoInfo" => {
                let ty = match self.ps(op, "m_AmmoType").as_deref() {
                    Some("eDisAmmoType_Bullet") => 0,
                    Some("eDisAmmoType_ExplosiveBullet") => 1,
                    Some("eDisAmmoType_Bolt") => 2,
                    Some("eDisAmmoType_SleepDart") => 3,
                    Some("eDisAmmoType_IncendiaryBolt") => 4,
                    Some("eDisAmmoType_SpringRazor") => 5,
                    Some("eDisAmmoType_Grenade") => 6,
                    _ => 7,
                };
                let (n, cap) = self.ammo[ty];
                self.write_var(op, "Count", Val::Int(n as i32));
                self.write_var(op, "Capacity", Val::Int(cap as i32));
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_WobWave" => {
                // Begin Wave, Add WOB, End Wave -> their outputs
                self.challenge_fx.push(crate::challenge::ChallengeFx::WobWave(input));
                self.fire(op, (input as usize).min(2));
            }
            "DisSeqAct_DLC05_SetMysteryFoe" => {
                let portrait = self.ps(op, "m_pPortrait").unwrap_or_default();
                self.challenge_fx.push(crate::challenge::ChallengeFx::MysteryFoe { portrait, blue: self.pb(op, "m_bIsBlue").unwrap_or(false) });
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_SetPowerWheelShortcuts" => {
                let slot = |base: &str, i: usize| self.ps(op, &if i == 0 { base.to_string() } else { format!("{base}[{i}]") }).filter(|s| s != "DPWI_None");
                let keys: [Option<String>; 10] = std::array::from_fn(|i| slot("m_KeyboardShortcuts", i));
                let pad: [Option<String>; 4] = std::array::from_fn(|i| slot("m_GamepadShortcuts", i));
                self.wheel_shortcuts.push((keys, pad));
                self.fire(op, 0);
            }
            // (no more than what they let go on: the arrows stay, the kill cam is the player's choice,
            // the fall's camera effect and the bent time's desaturation are the post-process's)
            // a property of its target read into its variables: Corvo's health or mana (`Health`,
            // `m_Mana`: the Brigmore intro's poison cloud hurting him only above 30, the Drop Attack
            // trial keeping his mana), a character's health (the Draper sewers' witch carrying hers
            // through her teleport); before, they read nothing
            "SeqAct_GetProperty" => {
                let name = self.ps(op, "PropertyName").unwrap_or_default();
                let v = self.read(op, "Target").into_iter().find_map(|t| match (t, name.as_str()) {
                    (Val::Player, "Health") => Some(self.readings.0),
                    (Val::Player, "m_Mana") => Some(self.readings.1),
                    (Val::Actor(a), "Health") => g.actors.get(a as usize).and_then(|ka| ka.spawner).and_then(|s| self.readings.2.get(&s).copied()),
                    _ => None,
                });
                if let Some(v) = v {
                    self.write(op, "Int", Val::Int(v.round() as i32));
                    self.write(op, "Float", Val::Float(v));
                }
                self.fire(op, 0);
            }
            // the trials' rounds: bolts left stuck about the arena cleared (`m_bDestroyArrows`), and
            // Bend Time's grey lessened (`m_fNewDesaturation`); before, both passed
            "DisSeqAct_DLC05_RemoveArrows" => {
                self.remove_arrows |= self.pb(op, "m_bDestroyArrows").unwrap_or(true);
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_SetBendTimeDesaturation" => {
                self.bend_desaturation = self.pf(op, "m_fNewDesaturation");
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_ForceKillCam" | "SeqAct_SetBlockRigidBody" | "SeqAct_ForceGarbageCollection" => {
                self.fire(op, 0);
            }
            "DisSeqAct_DLC05_FallSpeedFX" => {
                // Start, Stop -> Started, Stopped (`particles::fall_speed_fx`)
                self.fall_fx.push((op, input == 0));
                self.fire(op, if input == 0 { 0 } else { 1 });
            }
            "SeqAct_Interp" | "DisSeqAct_DLC05_Interp" => {
                // inputs: Play, Reverse, Stop, Pause, Change Dir
                let existing = self.latent.iter().position(|l| matches!(l, Latent::Interp { op: o, .. } if *o == op));
                match input {
                    0 | 1 | 4 => {
                        let forward = match input {
                            0 => true,
                            1 => false,
                            _ => match existing.map(|i| &self.latent[i]) {
                                Some(Latent::Interp { rate, .. }) => *rate < 0.0,
                                _ => true,
                            },
                        };
                        // (one barely moving, `PlayRate` 0.008: Coldridge's drifting light)
                        let play_rate = self.pf(op, "PlayRate").unwrap_or(1.0).max(1e-4);
                        // (Play again while it plays: back to its start with
                        // `bRewindOnPlay` and `bRewindIfAlreadyPlaying`, else on as it goes)
                        let rewind = input == 0 && self.pb(op, "bRewindOnPlay") == Some(true);
                        let restart = rewind && self.pb(op, "bRewindIfAlreadyPlaying") == Some(true);
                        if let Some(i) = existing {
                            if let Latent::Interp { rate, paused, t, .. } = &mut self.latent[i] {
                                *rate = if forward { play_rate } else { -play_rate };
                                *paused = false;
                                if restart {
                                    *t = 0.0;
                                }
                            }
                        } else {
                            let data = self.link_vars(op, "Data");
                            let prop = |k: &str| data.iter().find_map(|&v| g.vars[v as usize].props.get(k).cloned());
                            let len = match prop("InterpLength") {
                                Some(KVal::Float(f)) => f,
                                _ => 0.0,
                            };
                            let matinee = match prop("Matinee") {
                                Some(KVal::Int(i)) => Some(i as u32),
                                _ => None,
                            };
                            // the actors linked to each group (variable links named after it)
                            let binds: Vec<(u32, Vec<u32>)> = matinee
                                .and_then(|m| g.matinees.get(m as usize))
                                .map(|m| {
                                    m.groups
                                        .iter()
                                        .enumerate()
                                        .filter(|(_, gr)| !gr.name.is_empty())
                                        .map(|(gi, gr)| {
                                            let actors = self.read(op, &gr.name).into_iter().filter_map(|v| if let Val::Actor(a) = v { Some(a) } else { None }).collect();
                                            (gi as u32, actors)
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            // movers continue from where they were left
                            let mut t = self.interp_pos.get(&op).copied().unwrap_or(0.0);
                            if forward && t >= len {
                                t = 0.0;
                            } else if !forward && t <= 0.0 {
                                t = len;
                            }
                            // (one that always starts part way in, `bForceStartPos`: Play begins at
                            // `ForceStartPosition`, as `USeqAct_Interp::Play` sets it; the
                            // Brigmore ending's last stroke starts 5.25 s into its scene)
                            if input == 0 && self.pb(op, "bForceStartPos") == Some(true) {
                                t = self.pf(op, "ForceStartPosition").unwrap_or(0.0).clamp(0.0, len);
                            } else if rewind {
                                // (`bRewindOnPlay`: Play starts it over, not on from where it stopped)
                                t = 0.0;
                            }
                            // (one of its characters down, or no more its own: it can't begin, as
                            // roshan's r614/blink research found the original has it, 0x00638f70)
                            if matinee.and_then(|m| g.matinees.get(m as usize)).is_some_and(|m| {
                                let down: HashMap<u32, Call> = self.calls.iter().filter(|(_, c)| c.taken).map(|(a, c)| (*a, *c)).collect();
                                !down.is_empty() && scene_broken(&g, op, m, &binds, &down)
                            }) {
                                self.fire_desc(op, "Interrupted");
                                return;
                            }
                            // without cooked tracks (or for quick tests) the matinee only times out
                            let len = if matinee.is_none() && !full_matinee() { len.min(0.5) } else { len };
                            let looping = self.pb(op, "bLooping").unwrap_or(false);
                            let released = self.pins_pulled.remove(&op).unwrap_or_default();
                            self.latent.push(Latent::Interp { op, t, len, rate: if forward { play_rate } else { -play_rate }, looping, paused: false, matinee, binds, released, loops: Vec::new() });
                        }
                        self.fire_desc(op, "Started");
                    }
                    2 => {
                        if let Some(i) = existing {
                            if let Latent::Interp { t, .. } = self.latent[i] {
                                self.interp_pos.insert(op, t);
                            }
                            self.latent.remove(i);
                        }
                        self.fire_desc(op, "Stopped");
                    }
                    3 => {
                        if let Some(i) = existing {
                            if let Latent::Interp { paused, .. } = &mut self.latent[i] {
                                *paused = !*paused;
                            }
                        }
                    }
                    // a section's pin pulled (`SCT_Loop`: Lizzy Stride kept asleep in the
                    // pillory till the lever): it holds the scene no longer, let go at once
                    // where it says so (`ESBM_BreakImmediately`), else at its loop's end
                    _ => {
                        let pin = g.ops[op as usize].inputs.get(input as usize).and_then(|i| i.desc.strip_prefix("SCT_")).map(str::to_string);
                        match (pin, existing) {
                            (None, _) => {}
                            (Some(pin), Some(i)) => {
                                if let Latent::Interp { t, released, matinee, .. } = &mut self.latent[i] {
                                    if let Some((s, len, _, (_, now, _))) = matinee.and_then(|m| g.matinees.get(m as usize)).and_then(|m| pin_sections(m).into_iter().find(|p| p.2.eq_ignore_ascii_case(&pin))) {
                                        if now && *t >= s && *t < s + len {
                                            *t = s + len;
                                        }
                                    }
                                    if !released.iter().any(|r| r.eq_ignore_ascii_case(&pin)) {
                                        released.push(pin);
                                    }
                                }
                            }
                            (Some(pin), None) => self.pins_pulled.entry(op).or_default().push(pin),
                        }
                    }
                }
            }
            "SeqAct_AttachToEvent" => {
                let attachees = self.read(op, "Attachee");
                if let Some(KVal::List(evs)) = self.prop(op, "EventLinks").cloned() {
                    for e in evs {
                        let KVal::Op(ev) = e else { continue };
                        for a in &attachees {
                            if let Val::Actor(actor) = a {
                                let list = self.events_of.entry(*actor).or_default();
                                if !list.contains(&ev) {
                                    list.push(ev);
                                }
                            }
                        }
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_RiverKrustSpitAtTarget" => {
                let at = self.read(op, "SpitTarget").into_iter().find_map(|v| if let Val::Actor(a) = v { g.actors.get(a as usize).map(|a| Vec3::from(a.position)) } else { None });
                if let Some(at) = at {
                    for t in self.read(op, "RiverKrust") {
                        if let Val::Actor(a) = t {
                            if let Some(k) = g.actors.get(a as usize).and_then(|a| a.krust) {
                                self.krust_spits.push((k, at));
                            }
                        }
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_ActivateProjectileLauncher" => {
                for t in self.read(op, "Target") {
                    if let Val::Actor(a) = t {
                        if let Some(tr) = g.actors.get(a as usize).and_then(|a| a.trap) {
                            self.launches.push(tr);
                        }
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_ActivateRatSpawner" => {
                for t in self.read(op, "Target") {
                    if let Val::Actor(a) = t {
                        if let Some(r) = g.actors.get(a as usize).and_then(|a| a.rat_spawner) {
                            self.rat_spawns.push(r);
                        }
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_SetPlayerTravelDestination" => {
                self.travel = self.ps(op, "m_Tag");
                self.fire(op, 0);
            }
            "DisSeqAct_GotoPlayerTravelDestination" => {
                if let Some(t) = self.travel.clone() {
                    self.effects.push(Effect::Travel(t));
                }
                self.fire(op, 0);
            }

            // ---------------------------------------------------- the campaign
            "SeqAct_MultiLevelStreaming" | "SeqAct_LevelStreaming" => {
                let names: Vec<String> = match self.prop(op, "Levels") {
                    Some(KVal::List(l)) => l.iter().filter_map(|v| if let KVal::Str(s) = v { Some(s.clone()) } else { None }).collect(),
                    _ => self.ps(op, "LevelName").into_iter().collect(),
                };
                for n in names {
                    if input == 0 {
                        self.load_level(&n);
                    } else {
                        self.unload_level(&n);
                    }
                }
                self.fire(op, 0);
            }
            "SeqAct_PrepareMapChange" => {
                self.pending_map = self.ps(op, "MainLevelName").filter(|m| !m.is_empty() && m != "None");
                self.pending_levels = match self.prop(op, "InitiallyLoadedSecondaryLevelNames") {
                    Some(KVal::List(l)) => l.iter().filter_map(|v| if let KVal::Str(s) = v { Some(s.clone()) } else { None }).collect(),
                    _ => Vec::new(),
                };
                if let Some(i) = self.output_index(op, "Finished") {
                    self.fire(op, i);
                } else {
                    self.fire(op, 0);
                }
            }
            "SeqAct_CommitMapChange" => {
                // latent: carries on in the next map (see `campaign::resume`)
                match self.pending_map.take() {
                    Some(map) => self.campaign_fx.push(crate::campaign::CampaignFx::ChangeMap { map, tag: self.travel.clone(), op, levels: std::mem::take(&mut self.pending_levels) }),
                    None => self.fire(op, 0),
                }
            }
            "DisSeqAct_AddDarkness" => {
                // points onto the score (`Add`: never below 0); the campaign keeps it
                let n = self.pi(op, "m_Value").unwrap_or(0);
                self.darkness_score = self.darkness_score.saturating_add(n).max(0);
                self.darkness = crate::campaign::darkness_level(&self.darkness_levels, self.darkness_score);
                self.campaign_fx.push(crate::campaign::CampaignFx::Darkness(n));
                self.fire(op, 0);
            }
            "DisSeqAct_MissionStatsTracking" => {
                let tweak = self.ps(op, "m_pMissionStatsTweaks").unwrap_or_default();
                let tweak = tweak.rsplit('.').next().unwrap_or(&tweak).to_string();
                // (the chaos level its statistics call high from: the next mission's high-chaos
                // version's own)
                let high = self.read_f(op, "Chaos Level Threshold (End)", "m_ChaosLevelThreshold", 0.0) as i32;
                self.campaign_fx.push(if input == 0 { crate::campaign::CampaignFx::MissionBegin(tweak, high) } else { crate::campaign::CampaignFx::MissionEnd(tweak, high) });
                self.fire(op, 0);
            }
            "DisSeqAct_ShowMissionStats" => {
                let tweak = self.ps(op, "m_pMissionStatsTweaks").unwrap_or_default();
                let tweak = tweak.rsplit('.').next().unwrap_or(&tweak).to_string();
                self.campaign_fx.push(crate::campaign::CampaignFx::ShowStats { tweak, op });
            }
            "DisSeqAct_ApplyPlayerLoadout" => {
                let l = self.ps(op, "m_pPlayerLoadout").unwrap_or_default();
                self.campaign_fx.push(crate::campaign::CampaignFx::Loadout(l.rsplit('.').next().unwrap_or(&l).to_string()));
                self.fire(op, 0);
            }
            "DisSeqAct_AddAbstractItem" => {
                if let Some(i) = self.ps(op, "m_pItemToAdd") {
                    // `ChapterNotes_twk.HUB.ChapterLog_Hub_02` -> `HUB.ChapterLog_Hub_02`
                    let n = self.read_f(op, "m_Quantity", "m_Quantity", 1.0).max(1.0) as u32;
                    self.campaign_fx.push(crate::campaign::CampaignFx::AbstractItem(i.split_once('.').map(|x| x.1.to_string()).unwrap_or(i), n));
                }
                self.fire(op, 0);
            }
            "DisSeqAct_SetCurrentChapter" => {
                if let Some(c) = self.ps(op, "m_ChapterTag") {
                    self.campaign_fx.push(crate::campaign::CampaignFx::Chapter(c));
                }
                self.fire(op, 0);
            }
            "DisSeqAct_IncrementPlayerStat" => {
                if let Some(s) = self.ps(op, "m_StatToIncrement") {
                    self.campaign_fx.push(crate::campaign::CampaignFx::IncrementStat(s));
                }
                self.fire(op, 0);
            }
            "DisSeqAct_AIGoToActor" | "DisSeqAct_DLC05_AIGoToActor" => {
                // Start (0) sends them ("Out" at once, the rest as they get there, `went`),
                // Abort (1) lets them off and says nothing (0x00b90530, as roshan's r614/blink
                // research decoded it)
                if input == 0 {
                    let who = self.read(op, "Target").into_iter().filter_map(|v| if let Val::Actor(a) = v { g.actors.get(a as usize).and_then(|a| a.spawner) } else { None }).collect();
                    self.fire(op, 0);
                    self.send(op, who);
                } else {
                    self.go_tos.remove(&op);
                    self.ai_fx.push(crate::script_world::AiFx::StopGoing { op });
                }
            }

            // ---------------------------------------------------- dialogue
            "DisSeqAct_DialogInputs" => {
                let name = opd.inputs.get(input as usize).map(|i| i.desc.clone()).unwrap_or_default();
                // a character's tree named on the op (spoken by its target), else the one-shot
                // dialogue actor's own
                let named_tree = match self.prop(op, "m_pDialogTree") {
                    Some(KVal::Str(p)) if !p.is_empty() => self.tree_by_path.get(p).copied(),
                    _ => None,
                };
                let mut speakers: Vec<(u32, Option<usize>)> = Vec::new();
                // (its one-shot linked, or set on the op alone: Lord Shaw's duel, the Boyles'
                // doorman's "Come in", Campbell's shout for the guards; before, silent)
                for v in self.read_or_own(op, "DialogOneShot", "m_pDialogOneShot") {
                    if let Val::Actor(a) = v {
                        speakers.push((a, g.dialogs.iter().find(|d| d.actor == a).map(|d| d.tree as usize)));
                        // (its character answers for it)
                        if named_tree.is_none() {
                            for t in self.read(op, "Target") {
                                if let Val::Actor(p) = t {
                                    self.pawn_oneshot.insert(p, a);
                                }
                            }
                        }
                    }
                }
                if let Some(t) = named_tree {
                    for v in self.read(op, "Target") {
                        if let Val::Actor(a) = v {
                            speakers.push((a, Some(t)));
                        }
                    }
                }
                for (actor, tree) in speakers {
                    self.walk_speaker = Some(actor);
                    let conv = tree.and_then(|t| {
                        // (one it has already: the level's own for it, or its voice's)
                        if self.speaker_tree.get(&actor) != Some(&t) && self.level_tree.get(&actor) != Some(&t) {
                            if self.speaker_tree.contains_key(&actor) {
                                self.level_tree.entry(actor).or_insert(t);
                            } else {
                                self.speaker_tree.insert(actor, t);
                            }
                        }
                        self.enter_tree(t, &name).map(|c| (t, c))
                    });
                    match conv {
                        Some((t, ci)) => self.start_conversation(actor, t, ci),
                        None => self.latent.push(Latent::Dialog { actor, input: name.clone(), left: 2.0 }),
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_DialogScriptedChoice" | "DisSeqAct_DLC05_DialogScriptedChoice" => {
                // the player answers (choice.rs), down the output chosen
                let options: Vec<(usize, String)> = opd.outputs.iter().enumerate().filter(|(_, o)| !o.desc.eq_ignore_ascii_case("Player Busy")).map(|(i, o)| (i, o.desc.clone())).collect();
                if options.is_empty() {
                    self.fire(op, 0);
                } else {
                    // (its title, `m_Title` with `m_bUseTitle`: "Your Orders?")
                    let title = self.ps(op, "m_Title").filter(|t| self.pb(op, "m_bUseTitle") == Some(true) && !t.trim().is_empty()).unwrap_or_default();
                    self.effects.push(Effect::Choice(op, options, title));
                }
            }

            // ---------------------------------------------------- switches over Corvo's means
            "DisSeqAct_AdrenalineToggle" | "DisSeqAct_ToggleJournal" | "DisSeqAct_ToggleChoke" | "DisSeqAct_EnableSystemicTutorials" => {
                // enable (0), disable (1), toggle (2)
                let sw = &mut self.switches;
                let flag = match class.as_str() {
                    "DisSeqAct_AdrenalineToggle" => &mut sw.adrenaline_off,
                    "DisSeqAct_ToggleJournal" => &mut sw.journal_off,
                    "DisSeqAct_ToggleChoke" => &mut sw.choke_off,
                    _ => &mut sw.systemic_off,
                };
                *flag = match input {
                    0 => false,
                    1 => true,
                    _ => !*flag,
                };
                self.fire(op, 0);
            }
            "DisSeqAct_ToggleAchievementEval" => {
                // `eDisKismetToggleAchievementEval_Enable` / `_Disable` / `_Toggle`
                let how = self.ps(op, "m_eToggle").or_else(|| self.ps(op, "m_Toggle")).unwrap_or_default();
                let off = &mut self.switches.achievements_off;
                *off = if how.ends_with("Disable") || (how.is_empty() && input == 1) {
                    true
                } else if how.ends_with("Toggle") || (how.is_empty() && input == 2) {
                    !*off
                } else {
                    false
                };
                self.fire(op, 0);
            }
            // ---------------------------------------------------- characters and things
            "DisSeqAct_SeverLimb" => {
                let joint = self.ps(op, "m_JointName").unwrap_or_else(|| "neck_jnt".into());
                // (its piece hidden: the kennel's body's forearm and head; bleeding as one eaten,
                // its lower leg too)
                let [hide, eaten] = ["m_bHideLimb", "m_bShowEat"].map(|k| self.pb(op, k) == Some(true));
                self.severs.push((self.read(op, "Target"), joint, hide, eaten));
                self.fire(op, 0);
            }
            "DisSeqAct_PlayMusicBox" => {
                // force play (0), as it wishes (1), prevent play (2)
                for t in self.read(op, "Target") {
                    if let Some(s) = actor_spawner(&g, &t) {
                        match input {
                            0 => {
                                self.music_box.insert(s, true);
                            }
                            2 => {
                                self.music_box.insert(s, false);
                            }
                            _ => {
                                self.music_box.remove(&s);
                            }
                        }
                    }
                }
                self.fire(op, 0);
            }
            "SeqAct_ModifyProperty" => {
                // (the spawners' own: what they spawn takes them)
                let props: Vec<(String, String)> = match self.prop(op, "Properties") {
                    Some(KVal::List(l)) => l
                        .iter()
                        .filter_map(|p| match p {
                            KVal::List(kv) => match (kv.first(), kv.get(1)) {
                                (Some(KVal::Str(k)), Some(KVal::Str(v))) => Some((k.clone(), v.clone())),
                                _ => None,
                            },
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                for t in self.read(op, "Target") {
                    if let Some(s) = actor_spawner(&g, &t) {
                        let e = self.spawn_props.entry(s).or_default();
                        for (k, v) in &props {
                            e.retain(|(k2, _)| !k2.eq_ignore_ascii_case(k));
                            e.push((k.clone(), v.clone()));
                        }
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_SetBoneCharmEffect" => {
                let id = self.pi(op, "m_Effect").unwrap_or(-1);
                for t in self.read(op, "Target") {
                    if let Some(at) = self.pos_of(&t) {
                        self.charm_effects.push((at, id));
                    }
                }
                self.fire(op, 0);
            }
            // ---------------------------------------------------- the AI's places
            "DisSeqAct_ForbiddenZoneOverride" => {
                // set (0), clear (1)
                self.zone_overrides.push((self.read(op, "Target"), self.read(op, "Owning Factions"), self.read(op, "Forbidden Factions"), input == 0));
                self.fire(op, 0);
            }
            "DisSeqAct_AIProtectNeutralsOverride" => {
                // protect (0), don't care (1)
                self.protect_overrides.push((self.read(op, "Target"), Some(input == 0)));
                self.fire(op, 0);
            }
            "DisSeqAct_NPCIgnoreRBDamages" => {
                // allow (0: they hurt it), disallow (1)
                self.npc_flags.push((self.read(op, "Target"), 0, input == 1));
                self.fire(op, 0);
            }
            "DisSeqAct_NPCDisableTeleportOnNavmesh" => {
                // start (0), stop (1), reset (2)
                self.npc_flags.push((self.read(op, "NPC"), 1, input == 0));
                self.fire(op, 0);
            }
            "DisSeqAct_AIAmbush" => {
                // start (0), stop (1)
                self.ambush_cmds.push((self.read(op, "Target"), self.read(op, "Ambush Point"), input == 0));
                if let Some(i) = self.output_index(op, "Out") {
                    self.fire(op, i);
                }
            }
            // ---------------------------------------------------- level states
            "DisSeqAct_SaveLevelState" => {
                self.level_state_save = Some(self.pb(op, "m_bPartial").unwrap_or(false));
                self.fire(op, 0);
            }
            "DisSeqAct_DiscardLevelState" => {
                if let Some(n) = self.ps(op, "m_LevelName").filter(|n| !n.is_empty() && n != "None") {
                    self.level_state_discards.push(n);
                }
                self.fire(op, 0);
            }
            "DisSeqAct_DiscardAllLevelStates" => {
                self.level_state_discards.push("*".into());
                self.fire(op, 0);
            }
            "DisSeqAct_OutsiderConfig" => {
                // `m_DepthPriorityGroup` SDPG_Foreground (its lighting channels uninitialised:
                // as they were)
                if self.ps(op, "m_DepthPriorityGroup").is_none_or(|g| g.ends_with("Foreground")) {
                    for t in self.read(op, "Target") {
                        if let Some(s) = actor_spawner(&g, &t) {
                            if !self.foreground.contains(&s) {
                                self.foreground.push(s);
                            }
                        }
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_WatchTower" => {
                self.tower_cmds.push((self.read(op, "Target"), input as u8, self.read(op, "Track")));
                self.fire(op, 0);
            }
            "SeqAct_SetDamageInstigator" => {
                // (the PA speakers' prefab: shot, the player is held to have done it)
                let by = self.read(op, "Damage Instigator").into_iter().next().unwrap_or(Val::None);
                for t in self.read(op, "Target") {
                    if let Val::Actor(a) = t {
                        self.instigators.insert(a, by.clone());
                    }
                }
                self.fire(op, 0);
            }
            "DisSeqAct_GetPlayerStat" => {
                // `m_Stat`: `DisTweaks_PlayerStats.EDisPlayerStat`
                let name = PLAYER_STATS.get(self.pi(op, "m_Stat").unwrap_or(-1).max(0) as usize).copied().unwrap_or("");
                let v = self.stat_values.get(name).copied().unwrap_or(0);
                self.write(op, "Result", Val::Int(v as i32));
                if self.pb(op, "m_bResetStat").unwrap_or(false) && !name.is_empty() {
                    self.stat_resets.push(name.to_string());
                    self.stat_values.insert(name.to_string(), 0);
                }
                self.fire(op, 0);
            }
            // ---------------------------------------------------- places and motion
            "SeqAct_SetVelocity" => {
                // `Velocity Dir` scaled to `Velocity Mag` where one is given (else as it is)
                let dir = self.read(op, "Velocity Dir").into_iter().find_map(|v| if let Val::Vec3(d) = v { Some(d) } else { None });
                let mag = self.read(op, "Velocity Mag").into_iter().find_map(|v| v.as_f32()).or_else(|| self.pf(op, "VelocityMag")).unwrap_or(0.0);
                if let Some(d) = dir.or_else(|| match self.prop(op, "VelocityDir") {
                    Some(KVal::Vec3(v)) => Some(*v),
                    _ => None,
                }) {
                    let ue = Vec3::from(d);
                    let ue = if mag > 0.0 { ue.normalize_or_zero() * mag } else { ue };
                    let v = Vec3::from(dhcook::xform::ue_point(ue.to_array()));
                    for t in self.read(op, "Target") {
                        self.effects.push(Effect::Velocity(t, v));
                    }
                }
                self.fire(op, 0);
            }
            "SeqAct_SetLocation" => {
                let vec = |vals: Vec<Val>| vals.into_iter().find_map(|v| if let Val::Vec3(d) = v { Some(d) } else { None });
                let at = vec(self.read(op, "Location")).or_else(|| match self.prop(op, "LocationValue") {
                    Some(KVal::Vec3(v)) if self.pb(op, "bSetLocation").unwrap_or(true) => Some(*v),
                    _ => None,
                });
                let rot = vec(self.read(op, "Rotation")).or_else(|| match self.prop(op, "RotationValue") {
                    Some(KVal::Vec3(v)) if self.pb(op, "bSetRotation").unwrap_or(false) => Some(*v),
                    _ => None,
                });
                let pos = at.map(|p| Vec3::from(dhcook::xform::ue_point(p)));
                let yaw = rot.map(|r| dhcook::xform::ue_yaw_to_bevy(r[1] as i32));
                for t in self.read(op, "Target") {
                    self.effects.push(Effect::Place(t, pos, yaw));
                }
                self.fire(op, 0);
            }
            "SeqAct_GetLocationAndRotation" => {
                if let Some(t) = self.read(op, "Target").into_iter().next() {
                    if let Some(p) = self.pos_of(&t) {
                        self.write(op, "Location", Val::Vec3([p.x / dhcook::xform::UNIT, p.z / dhcook::xform::UNIT, p.y / dhcook::xform::UNIT]));
                    }
                    let yaw = match &t {
                        Val::Actor(a) => g.actors.get(*a as usize).map(|a| a.yaw),
                        _ => None,
                    };
                    if let Some(y) = yaw {
                        // (UE's rotation units, 65536 a turn; the cooked yaw is the game's)
                        let ue = -(y - std::f32::consts::FRAC_PI_2) * 32768.0 / std::f32::consts::PI;
                        self.write(op, "Rotation Vector", Val::Vec3([0.0, ue, 0.0]));
                    }
                }
                self.fire(op, 0);
            }
            "SeqAct_ConsoleCommand" => {
                // the maps' own way on when played without the campaign ("start L_Tower_P")
                let cmds: Vec<String> = match self.prop(op, "Commands") {
                    Some(KVal::List(l)) => l.iter().filter_map(|c| if let KVal::Str(s) = c { Some(s.clone()) } else { None }).collect(),
                    _ => Vec::new(),
                };
                for c in cmds {
                    let mut w = c.split_whitespace();
                    if let (Some(verb), Some(map)) = (w.next(), w.next()) {
                        if verb.eq_ignore_ascii_case("start") || verb.eq_ignore_ascii_case("open") {
                            self.effects.push(Effect::StartMap(map.to_string()));
                        }
                    }
                }
                self.fire(op, 0);
            }
            // ---------------------------------------------------- the editor's own
            // (logging, debug console triggers, texture streaming hints, the physics bones'
            // sync, the sound capture box: nothing in the game; `SeqAct_WaitForLevelsVisible`:
            // the streamed levels are in as soon as they're loaded)
            "SeqAct_Log" | "SeqAct_StreamInTextures" | "SeqAct_WaitForLevelsVisible" | "SeqAct_UpdatePhysBonesFromAnim" | "DisSeqAct_SetActiveSoundCaptureBox" => {
                if !opd.outputs.is_empty() {
                    self.fire(op, 0);
                }
            }

            // unknown condition (after every known one): take the negative branch when there is one
            c if c.starts_with("DisSeqCond") || c.starts_with("SeqCond") => {
                self.fire(op, if opd.outputs.len() > 1 { 1 } else { 0 });
            }
            // events only fire from the world
            c if c.starts_with("SeqEvent") || c.starts_with("DisSeqEvent") || c.starts_with("SeqEvt") || c.starts_with("DisSeqEvt") => {}
            // everything else passes through
            _ => {
                if !opd.outputs.is_empty() {
                    self.fire(op, 0);
                }
            }
        }
    }

    /// Raise the output named `name` of the tree `actor` speaks (`DisSeqEvent_DialogOutputs`):
    /// the dialogue actor's own events, and those on the tree, whoever speaks it, he their
    /// instigator; whether there is one.
    fn dialog_output(&mut self, actor: Option<u32>, tree: Option<usize>, name: &str) -> bool {
        let own = actor.and_then(|a| self.events_of.get(&a)).cloned().unwrap_or_default();
        let shared = tree.and_then(|t| self.g.dialog_trees.get(t)).and_then(|t| self.tree_events.get(&t.path)).cloned().unwrap_or_default();
        let mut hit = false;
        for ev in own.into_iter().chain(shared) {
            if self.g.ops[ev as usize].class == "DisSeqEvent_DialogOutputs" {
                if let Some(i) = self.output_index(ev, name) {
                    self.event(ev, i, actor.map(Val::Actor));
                    hit = true;
                }
            }
        }
        hit
    }

    /// The player answered a conversation's choice (its speaker's): on down that option.
    fn answer_conversation(&mut self, actor: u32, step: usize) {
        if self.trace {
            info!("kismet: conversation answer: actor {actor} step {step} ({} conversations)", self.convs.len());
        }
        if let Some(c) = self.convs.iter_mut().find(|c| c.0 == actor) {
            c.3 = step;
            c.4 = 0.0;
        }
    }

    /// Advance the conversations: subtitles, matinees and the events they raise.
    fn tick_conversations(&mut self, dt: f32) {
        let g = self.g.clone();
        let mut convs = std::mem::take(&mut self.convs);
        for c in convs.iter_mut() {
            c.4 -= dt;
            let Some(cv) = g.dialog_trees.get(c.1).and_then(|t| t.conversations.get(c.2)) else {
                c.3 = usize::MAX;
                continue;
            };
            let steps = &cv.steps;
            // its speaker going down or turning to something else, or the player gone from a
            // conversation that wants them near: it breaks off (`DisConvoEndReasonEnum`; one
            // begun while searching or fighting goes on as long as that does)
            // (or the one it is had with)
            let busy = [Some(c.0), self.conv_partner.get(&c.0).copied()].into_iter().flatten().filter_map(|a| self.busy(a)).max_by_key(|b| match b {
                Busy::Down => 2,
                Busy::Fighting => 1,
                Busy::Noticing => 0,
            });
            let now = (busy, self.speaker_down(c.0));
            let changed = self.conv_busy.insert(c.0, now) != Some(now);
            if (c.3 < steps.len() || c.4 > 0.0) && !self.conv_ending.contains(&c.0) {
                // (one playing out its scene isn't broken off by the scene's own doings: the
                // Brigmore Witches' opening puts its speaking assassin to sleep as Corvo comes in,
                // and before, its "IntroFinishedLow" never came and the game stood still there)
                // (its scene playing, or just played out and not yet gone on from)
                let in_scene = self.conv_soiree.contains_key(&c.0);
                let reason = match busy.filter(|_| changed) {
                    Some(Busy::Down) if in_scene => None,
                    Some(Busy::Down) => Some("death"),
                    Some(Busy::Fighting) if cv.blocking || cv.stop_for_combat || !scripted_talk(&g.dialog_trees[c.1], c.2 as u32) => Some("behaviour change"),
                    Some(Busy::Noticing) if !cv.blocking || cv.stop_for_notice => Some("behaviour change"),
                    _ => None,
                };
                // (the player walking away is looked for once a conversation: its own way, else
                // it breaks off)
                let away = reason.is_none() && !cv.blocking_player && !self.walked_away.contains(&c.0) && cv.near.is_some_and(|r| !self.player_near(c.0, r));
                if away {
                    self.walked_away.insert(c.0);
                }
                if let (true, Some(w)) = (away, cv.walked_away) {
                    if self.trace {
                        info!("kismet: conversation {}: the player walked away", cv.label);
                    }
                    c.3 = w as usize;
                    c.4 = 0.0;
                    self.interrupt_scenes(c.0);
                } else if let Some(reason) = reason.or(away.then_some("player walked away")) {
                    if self.trace {
                        info!("kismet: conversation {} interrupted ({reason})", cv.label);
                    }
                    self.conv_ending.insert(c.0);
                    c.3 = cv.interrupted.map(|b| b as usize).unwrap_or(steps.len());
                    c.4 = 0.0;
                    self.interrupt_scenes(c.0);
                }
            }
            // (breaking off, its "Interrupted" way runs to its first line, which plays out; a
            // speaker down says nothing)
            let ending = self.conv_ending.contains(&c.0);
            let silent = self.busy(c.0) == Some(Busy::Down);
            let mute = |speaker: i32| ending && speaker == 0 && silent;
            let mut voice_len = None;
            let mut reach = None;
            let mut to = None;
            // (a soiree's matinee played out before what follows it)
            if c.4 <= 0.0 {
                if let Some(ops) = self.conv_soiree.get(&c.0) {
                    let playing = |op: &u32| self.latent.iter().any(|l| matches!(l, Latent::Interp { op: o, .. } if o == op));
                    if !ending && ops.iter().any(playing) {
                        c.4 = 0.1;
                    } else {
                        self.conv_soiree.remove(&c.0);
                    }
                }
            }
            while c.4 <= 0.0 && c.3 < steps.len() {
                match &steps[c.3] {
                    dhcook::format::KDialogStep::Reach(radius, main) => reach = Some((*radius, *main)),
                    dhcook::format::KDialogStep::Voice(event) => {
                        // the speaker's voice; its length times the line
                        let slot = if let Some(dhcook::format::KDialogStep::Line(_, s)) = steps.get(c.3 + 1) { *s } else { 0 };
                        if !mute(slot) {
                            let by = self.slot_speaker(c.0, slot);
                            let event = self.recorded(by, event);
                            voice_len = crate::audio::event_length(&event);
                            self.effects.push(Effect::Voice(event, Some(by.map(Val::Actor).unwrap_or(Val::Player))));
                        }
                    }
                    dhcook::format::KDialogStep::To(slot, look) => to = Some((*slot, *look)),
                    dhcook::format::KDialogStep::Pause(_) if ending => {}
                    dhcook::format::KDialogStep::Pause(secs) => c.4 = *secs,
                    dhcook::format::KDialogStep::Line(_, speaker) if mute(*speaker) => {}
                    dhcook::format::KDialogStep::Line(text, speaker) => {
                        let dur = voice_len.take().map(|l| l + 0.25).unwrap_or(1.2 + text.chars().count() as f32 / 15.0);
                        let by = self.slot_speaker(c.0, *speaker);
                        // (whom it is said to, and how it looks at them, till the next)
                        match to.take().zip(by) {
                            Some(((slot, look), by)) => {
                                let to = if slot < 0 || look == 5 { None } else { Some(self.slot_speaker(c.0, slot)) };
                                self.addressed.insert(c.0, Address { by, to, look });
                            }
                            None => {
                                self.addressed.remove(&c.0);
                            }
                        }
                        self.effects.push(Effect::Line(text.clone(), dur, by, reach.take().unwrap_or((30.0, true))));
                        c.4 = dur;
                        if ending {
                            c.3 = steps.len();
                            continue;
                        }
                    }
                    dhcook::format::KDialogStep::SetFlag(f) => {
                        self.flags.insert(f.clone(), true);
                    }
                    // the player's view held on a speaker (slot 0 the tree's own, the others a
                    // one-shot's further speakers, else the dialogue actor's) or a thing
                    dhcook::format::KDialogStep::LookAt { .. } if ending => {}
                    dhcook::format::KDialogStep::LookAt { speaker, at, blend, limits, zoom, duration } => {
                        let who = speaker.map(|s| self.slot_speaker(c.0, s).unwrap_or(c.0));
                        self.conv_look = Some(ConvLook {
                            owner: c.0,
                            speaker: who,
                            point: at.map(Vec3::from),
                            at: at.map(Vec3::from),
                            blend: blend.max(0.0),
                            t: 0.0,
                            limits: limits.map(|l| (l[0].to_radians(), l[1].to_radians())),
                            // (a share of none: no zoom)
                            zoom: zoom.filter(|z| *z > 0.0).map(|z| (z / 100.0).clamp(0.005, 1.0)),
                            left: duration.filter(|d| *d > 0.0),
                        });
                        if self.trace {
                            info!("kismet: conversation {}: the player looks at {:?}", cv.label, who.map(|a| g.actors.get(a as usize).map(|x| x.name.clone())).unwrap_or_else(|| at.map(|p| format!("{p:?}"))));
                        }
                    }
                    // (a label passed: remembered by the speaker and by the player)
                    dhcook::format::KDialogStep::Label(l) => {
                        for who in [c.0, u32::MAX] {
                            self.labels.insert((who, cv.path.clone(), l.clone()));
                        }
                    }
                    dhcook::format::KDialogStep::StopLook => {
                        if self.conv_look.as_ref().is_some_and(|l| l.owner == c.0) {
                            self.conv_look = None;
                        }
                    }
                    // the player answers (or, not answering, the conversation ends)
                    dhcook::format::KDialogStep::Choice(_) if ending => {
                        c.3 = steps.len();
                        continue;
                    }
                    dhcook::format::KDialogStep::Choice(options) => {
                        let opts: Vec<(usize, String)> = options.iter().map(|(t, at)| (*at as usize, t.clone())).collect();
                        if self.trace {
                            info!("kismet: conversation choice: actor {} {:?}", c.0, opts);
                        }
                        self.effects.push(Effect::Choice(CONV_CHOICE | c.0, opts, String::new()));
                        c.3 = steps.len();
                        c.4 = 30.0;
                        continue;
                    }
                    dhcook::format::KDialogStep::End => {
                        c.3 = steps.len();
                        continue;
                    }
                    // (it goes on as another conversation of the tree, `DisConv_ConversationRef`,
                    // with that one's own ways: Daud's briefing in The Brigmore Witches goes on to
                    // its scene, Thomas's word after and the choice to leave; before, each ended
                    // where it named the next. One broken off, or the next played once already,
                    // ends)
                    dhcook::format::KDialogStep::Goto(path) => {
                        let next = g.dialog_trees.get(c.1).and_then(|t| t.conversations.iter().position(|x| x.path == *path)).filter(|&i| {
                            let n = &g.dialog_trees[c.1].conversations[i];
                            !ending && !(n.once && self.fired_convs.contains(&n.path))
                        });
                        let Some(next) = next else {
                            c.3 = steps.len();
                            continue;
                        };
                        if self.trace {
                            info!("kismet: conversation {} goes on as {}", cv.label, g.dialog_trees[c.1].conversations[next].label);
                        }
                        self.fired_convs.insert(path.clone());
                        self.walked_away.remove(&c.0);
                        c.2 = next;
                        c.3 = 0;
                        break;
                    }
                    dhcook::format::KDialogStep::Branch(kind, begins) => {
                        let k = self.pick_branch(kind, c.0, (c.1, c.2, c.3), true).map(|(k, key, st)| {
                            self.branches.insert(key, st);
                            k
                        });
                        if self.trace {
                            info!("kismet: conversation branch {kind:?}: output {k:?}");
                        }
                        c.3 = k.and_then(|k| begins.get(k).copied().flatten()).map(|b| b as usize).unwrap_or(steps.len());
                        continue;
                    }
                    dhcook::format::KDialogStep::Darkness(level, begins) => {
                        c.3 = begins[darkness_branch(self.darkness, *level)].map(|b| b as usize).unwrap_or(steps.len());
                        continue;
                    }
                    // (skipped in a conversation that doesn't hold its speakers)
                    dhcook::format::KDialogStep::Matinee(_) if !cv.blocking => {}
                    dhcook::format::KDialogStep::Matinee(guid) => {
                        let mut ops = Vec::new();
                        for (i, op) in g.ops.iter().enumerate() {
                            if op.class == "SeqAct_Interp" && matches!(op.props.get("m_MatineeGUID"), Some(KVal::Str(x)) if x == guid) {
                                self.activate(i as u32, 0, false);
                                ops.push(i as u32);
                            }
                        }
                        self.conv_soiree.insert(c.0, ops);
                        c.4 = 0.6;
                        if ending {
                            c.3 = steps.len();
                            continue;
                        }
                    }
                    dhcook::format::KDialogStep::Remote(name) => {
                        // the speaker's or its tree's outputs first, else a level remote event
                        if !self.dialog_output(Some(c.0), Some(c.1), name) {
                            for ev in self.remote.get(&name.to_ascii_lowercase()).cloned().unwrap_or_default() {
                                self.event(ev, 0, None);
                            }
                        }
                    }
                }
                c.3 += 1;
            }
        }
        convs.retain(|c| c.3 < g.dialog_trees.get(c.1).and_then(|t| t.conversations.get(c.2)).map(|cv| cv.steps.len()).unwrap_or(0) || c.4 > 0.0);
        self.convs.extend(convs);
        // (the view let go with its conversation, or its time out)
        if let Some(l) = self.conv_look.as_mut() {
            l.t += dt;
            if let Some(left) = l.left.as_mut() {
                *left -= dt;
            }
        }
        if self.conv_look.as_ref().is_some_and(|l| l.left.is_some_and(|t| t <= 0.0) || !self.convs.iter().any(|c| c.0 == l.owner)) {
            self.conv_look = None;
        }
    }

    /// The output a branch takes now, with the state it leaves (`DisConvGlobalMan`'s rules:
    /// the random pick by weights, not the last again where it can; the turn staying on its
    /// last output unless looping; a shuffled turn "Depleted" past its end). `at` is the tree,
    /// conversation and node or step; `in_conv` within a running conversation, where a
    /// finished shuffled turn repeats its order (outside one it is shuffled anew).
    fn pick_branch(&self, b: &dhcook::format::KBranch, speaker: u32, at: (usize, usize, usize), in_conv: bool) -> Option<(usize, BranchKey, BranchState)> {
        use dhcook::format::KBranch;
        let owner = match b {
            KBranch::Sequential { global: false, .. } | KBranch::Shuffled { global: false, .. } => speaker,
            _ => u32::MAX,
        };
        let key = (owner, at.0, at.1, at.2);
        let mut st = self.branches.get(&key).cloned().unwrap_or_default();
        let k = match b {
            KBranch::Random { .. } | KBranch::Sequential { .. } | KBranch::Shuffled { .. } => pick_turn(b, &mut st, in_conv)?,
            _ => self.condition(b, (speaker != u32::MAX).then_some(speaker))?,
        };
        Some((k, key, st))
    }

    /// The output a branch on the state of the story takes (a story flag, a conversation had,
    /// a task's state, an objective); none for one at random or in turn.
    pub(crate) fn condition(&self, b: &dhcook::format::KBranch, speaker: Option<u32>) -> Option<usize> {
        use dhcook::format::KBranch;
        Some(match b {
            KBranch::Random { .. } | KBranch::Sequential { .. } | KBranch::Shuffled { .. } => return None,
            KBranch::StoryFlag(f) => self.flag(f) as usize,
            KBranch::Fired(p) => self.fired_convs.contains(p) as usize,
            KBranch::TaskState(t) => match self.tasks.get(t).map(|s| s.0) {
                None | Some(TaskState::Inactive) => 0,
                Some(TaskState::Active) => 1,
                Some(TaskState::Completed) => 2,
                Some(TaskState::Failed) => 3,
            },
            KBranch::ObjectiveDone(o) => self.tasks.get(o).is_some_and(|s| s.0 == TaskState::Completed) as usize,
            KBranch::HasObjective(o) => self.objectives.contains(o) as usize,
            // (the speaker: its character, or those answering for a one-shot; the one who set it
            // off is Corvo, or what he possesses)
            KBranch::Suspicion => speaker.is_some_and(|a| self.speaker_suspecting.contains(&a) || self.pawn_oneshot.iter().any(|(p, o)| *o == a && self.speaker_suspecting.contains(p))) as usize,
            KBranch::StoryGroup { initiator, groups } => {
                let who = if *initiator { self.player_group.clone().unwrap_or_default() } else { speaker.map(|a| self.group_of(a)).unwrap_or_default() };
                groups.iter().position(|g| !who.is_empty() && *g == who).unwrap_or(groups.len())
            }
            KBranch::Possessed { initiator } => (if *initiator { self.player_group.is_some() } else { speaker.is_some_and(|a| self.speakers_of(a).iter().any(|p| self.speaker_possessed.contains(p))) }) as usize,
            KBranch::Seen { player, conv, label } => {
                let who = if *player { Some(u32::MAX) } else { speaker };
                who.is_some_and(|w| self.labels.contains(&(w, conv.clone(), label.clone()))) as usize
            }
            KBranch::Equipped(class) => self.equipped.iter().any(|c| c.eq_ignore_ascii_case(class)) as usize,
            KBranch::Tweaks { initiator, tweaks } => {
                // (the one who set it off: Corvo, the player's tweak, unless he possesses
                // something; the speaker: its character's)
                let own: Vec<String> = if *initiator {
                    if self.player_group.is_some() {
                        Vec::new()
                    } else {
                        vec!["Twk_Pawn_DefaultPlayer".to_string()]
                    }
                } else {
                    speaker.and_then(|a| self.speakers_of(a).iter().find_map(|p| self.speaker_tweaks.get(p).cloned())).unwrap_or_default()
                };
                tweaks.iter().position(|(t, exact)| if *exact { own.first() == Some(t) } else { own.contains(t) }).unwrap_or(tweaks.len())
            }
            KBranch::Available => speaker.is_some_and(|a| !self.speaker_down(a) && !self.speaker_at(a).is_empty()) as usize,
            // (none known: otherwise)
            KBranch::CombatStatus => speaker.and_then(|a| self.speakers_of(a).iter().find_map(|p| self.speaker_status.get(p).copied())).unwrap_or(3) as usize,
            KBranch::HasItem { item, class } => self.owned.iter().any(|o| (!item.is_empty() && o.eq_ignore_ascii_case(item)) || (!class.is_empty() && o.eq_ignore_ascii_case(class))) as usize,
            KBranch::Faction { initiator, factions } => {
                // (the one who set it off: the player's own faction, Corvo's or Daud's)
                let pos = if *initiator {
                    factions.iter().position(|f| dhcook::format::is_player_faction(f))
                } else {
                    let own = speaker.and_then(|a| self.speakers_of(a).iter().find_map(|p| self.speaker_faction.get(p).cloned())).unwrap_or_default();
                    factions.iter().position(|f| !own.is_empty() && f.eq_ignore_ascii_case(&own))
                };
                pos.unwrap_or(factions.len())
            }
            // (the speaker against the one who set it off or the player, Corvo: how its character
            // takes him; two of the same, allies)
            KBranch::Relationship { a, b } => {
                if a == b || (*a != 0 && *b != 0) {
                    0
                } else {
                    speaker.and_then(|s| self.speakers_of(s).iter().find_map(|p| self.speaker_relation.get(p).copied())).unwrap_or(1) as usize
                }
            }
            KBranch::Spawner { initiator, spawners } => {
                let names: Vec<&str> = if *initiator { Vec::new() } else { speaker.map(|a| self.speakers_of(a)).unwrap_or_default().iter().filter_map(|p| self.g.actors.get(*p as usize)).map(|x| x.name.as_str()).collect() };
                spawners.iter().position(|s| names.iter().any(|n| n.eq_ignore_ascii_case(s))).unwrap_or(spawners.len())
            }
        })
    }

    /// The characters speaking for an actor: itself, and those answering for a one-shot.
    fn speakers_of(&self, actor: u32) -> Vec<u32> {
        let mut all = vec![actor];
        all.extend(self.pawn_oneshot.iter().filter(|(_, o)| **o == actor).map(|(p, _)| *p));
        all
    }

    /// A speaker's story group (`Twk_ID_...`), its own or its character's.
    fn group_of(&self, actor: u32) -> String {
        self.speakers_of(actor).iter().find_map(|a| self.speaker_group.get(a).cloned()).unwrap_or_default()
    }

    /// Who says a conversation's own lines: a one-shot dialogue actor's character
    /// (`m_MeSpeaker`), else the speaker itself.
    fn voice_of(&self, actor: u32) -> u32 {
        self.g.dialogs.iter().find(|d| d.actor == actor).and_then(|d| d.me).unwrap_or(actor)
    }

    /// Where a conversation's speaker stands: its character, or the characters answering for
    /// a one-shot dialogue actor (none known: nowhere).
    fn speaker_at(&self, actor: u32) -> Vec<Vec3> {
        if self.g.actors.get(actor as usize).is_some_and(|a| a.spawner.is_some()) {
            return self.speaker_pos.get(&actor).copied().into_iter().collect();
        }
        self.pawn_oneshot.iter().filter(|(_, o)| **o == actor).filter_map(|(p, _)| self.speaker_pos.get(p).copied()).collect()
    }

    /// The player is near enough a speaker for a conversation that wants them near
    /// (`m_bPlayerMustBeNear`: within the radius of a speaker, as far as is known).
    fn player_near(&self, actor: u32, radius: f32) -> bool {
        let Some(p) = self.player_pos else { return true };
        let at = self.speaker_at(actor);
        at.is_empty() || at.iter().any(|s| s.distance(p) < radius)
    }

    /// Whether a speaker is down: of a one-shot dialogue actor, the character speaking for it
    /// (`m_MeSpeaker`), not the others it is attached to. Before, any of them down silenced it: a
    /// guard knocked out in the Timsh streets, and Billie Lurk never offered the way out.
    fn speaker_down(&self, actor: u32) -> bool {
        let is_down = |a: u32| self.speaker_busy.get(&a) == Some(&Busy::Down);
        match self.g.dialogs.iter().find(|d| d.actor == actor).and_then(|d| d.me) {
            Some(me) => is_down(actor) || is_down(me),
            None => self.busy(actor) == Some(Busy::Down),
        }
    }

    /// Whether one of a conversation's speakers is as it can't start with (`m_bNotWhileInCombat`,
    /// `m_bNotWhileSuspicious`, `m_bNotWhileFearful`), had by `owner`, set off by `with`.
    fn barred(&self, owner: u32, cv: &dhcook::format::KConversation, with: Option<u32>) -> bool {
        // (one that holds its speakers doesn't start with one fighting, searching or in fear, but
        // where it says it may: the behaviours' answer 0x00AE4BC0, decoded for this rewrite)
        if cv.blocking && !cv.while_aware {
            let speakers = [Some(owner), with].into_iter().flatten().chain(cv.slots.iter().filter_map(|s| self.slot_speaker(owner, *s)));
            for a in speakers {
                if matches!(self.busy(a), Some(Busy::Fighting | Busy::Noticing)) {
                    if self.trace {
                        info!("kismet: {} waits: speaker {a} is fighting or searching", cv.path);
                    }
                    return true;
                }
            }
        }
        cv.barred.iter().any(|(slot, when)| {
            let who = if *slot == 1 { with.or_else(|| self.slot_speaker(owner, 1)) } else { self.slot_speaker(owner, *slot) };
            let Some(who) = who else { return false };
            let suspects = self.speaker_suspecting.contains(&who);
            let now = match self.speaker_status.get(&who) {
                Some(0) if self.speaker_busy.get(&who) != Some(&Busy::Down) => 1,
                Some(1) => 2,
                Some(2) => 4,
                _ => 0,
            } | if suspects { 2 } else { 0 };
            // (0x00CB67D0: the tree's own speaker and this one, no wall between them)
            let apart = when & 8 != 0 && self.slot_speaker(owner, 0).is_some_and(|me| self.speakers_apart.contains(&(me, who)));
            apart || when & now != 0
        })
    }

    /// The pairs of speakers whose conversations need them in sight of each other.
    fn sight_pairs(&self) -> Vec<(u32, u32)> {
        let mut out = Vec::new();
        for (tree, slot) in self.sight_slots.iter().flatten() {
            for owner in self.speaker_tree.iter().chain(&self.level_tree).filter(|(_, t)| *t == tree).map(|(a, _)| *a) {
                if let (Some(me), Some(who)) = (self.slot_speaker(owner, 0), self.slot_speaker(owner, *slot)) {
                    if me != who && !out.contains(&(me, who)) {
                        out.push((me, who));
                    }
                }
            }
        }
        out
    }

    /// What a speaker (or one answering for a one-shot dialogue actor) is doing that its
    /// conversation minds: the most pressing.
    fn busy(&self, actor: u32) -> Option<Busy> {
        let mut all = vec![self.speaker_busy.get(&actor).copied()];
        all.extend(self.pawn_oneshot.iter().filter(|(_, o)| **o == actor).map(|(p, _)| self.speaker_busy.get(p).copied()));
        let all: Vec<Busy> = all.into_iter().flatten().collect();
        [Busy::Down, Busy::Fighting, Busy::Noticing].into_iter().find(|b| all.contains(b))
    }

    /// An objective completed or failed: its notice, its state, and the scripts told
    /// (`DisSeqEvent_ObjectiveCompleted`). One already so is left be (completed by its tasks, then
    /// by its script as well, it is told once).
    fn end_objective(&mut self, path: &str, s: TaskState) {
        if self.tasks.get(path).is_some_and(|t| t.0 == s) {
            return;
        }
        let g = self.g.clone();
        if let Some(o) = g.objectives.iter().find(|o| o.path == path) {
            let state = if s == TaskState::Completed { crate::objnotify::ObjState::Completed } else { crate::objnotify::ObjState::Failed };
            self.effects.push(Effect::Objective(crate::objnotify::ObjectiveNotice { name: o.text.clone(), state, tasks: Vec::new() }));
        }
        self.tasks.insert(path.to_string(), (s, false));
        for ev in 0..g.ops.len() as u32 {
            if g.ops[ev as usize].class == "DisSeqEvent_ObjectiveCompleted" && matches!(g.ops[ev as usize].props.get("m_pObjective"), Some(KVal::Str(p)) if p == path) {
                self.event(ev, 0, None);
            }
        }
    }

    /// The objective a task is of, when known, and whether it is given and under way (the task
    /// actions' `m_bOnlyOnTasksInActiveObjectives`: by the class, only such tasks are touched).
    fn task_objective(&self, task: &str) -> Option<(&dhcook::format::KObjective, bool)> {
        let o = self.g.objectives.iter().find(|o| o.tasks.iter().any(|t| t.path == task))?;
        let on = self.objectives.contains(&o.path) && self.tasks.get(&o.path).is_none_or(|s| s.0 == TaskState::Active);
        Some((o, on))
    }

    /// The characters a conversation had by `owner` can't be had without: whoever speaks for it, and
    /// a one-shot's further speakers it names.
    fn needed(&self, owner: u32, cv: &dhcook::format::KConversation) -> Vec<u32> {
        [0].iter().chain(&cv.slots).filter_map(|s| self.slot_speaker(owner, *s)).collect()
    }

    /// Start a conversation of a tree, spoken by `actor`. One of its speakers in another that ranks
    /// as high (`m_Priority`) isn't free for it, and it isn't had; from lower ones it takes them, and
    /// those end (the speakers' availability, 0x00C9D1F0, as roshan's r614/blink research decoded it).
    /// The scenes a conversation plays break off with it (`Interrupted`; 0x00CA9640), but for
    /// those told not to (`m_bShouldNotBeInterruptedByDialog`, 0x00612A60).
    fn interrupt_scenes(&mut self, actor: u32) {
        let g = self.g.clone();
        for op in self.conv_soiree.remove(&actor).unwrap_or_default() {
            if matches!(g.ops[op as usize].props.get("m_bShouldNotBeInterruptedByDialog"), Some(KVal::Bool(true))) {
                continue;
            }
            let Some(i) = self.latent.iter().position(|l| matches!(l, Latent::Interp { op: o, .. } if *o == op)) else { continue };
            let Latent::Interp { t, matinee, binds, .. } = self.latent.remove(i) else { continue };
            if self.trace {
                info!("kismet: scene {}#{op} breaks off with its conversation at {t:.1}", g.ops[op as usize].name);
            }
            self.interp_pos.insert(op, t);
            // (its things hidden, or let fall)
            for (gi, gr) in matinee.and_then(|m| g.matinees.get(m as usize)).iter().flat_map(|m| m.groups.iter().enumerate()).filter(|(_, gr)| gr.left > 0) {
                for a in binds.iter().filter(|b| b.0 == gi as u32).flat_map(|b| &b.1) {
                    match gr.left {
                        1 => self.effects.push(Effect::Hide(Val::Actor(*a), Some(true))),
                        _ => self.set_physics.push((vec![Val::Actor(*a)], "PHYS_RigidBody".into())),
                    }
                }
            }
            self.fire_desc(op, "Interrupted");
        }
    }

    fn start_conversation(&mut self, actor: u32, tree: usize, conv: u32) {
        let g = self.g.clone();
        if let Some(cv) = g.dialog_trees.get(tree).and_then(|t| t.conversations.get(conv as usize)) {
            let needs = self.needed(actor, cv);
            let mut taken = Vec::new();
            for c in &self.convs {
                let Some(had) = g.dialog_trees.get(c.1).and_then(|t| t.conversations.get(c.2)) else { continue };
                // (its last scene has played out: it is over, though its end hasn't been looked at yet,
                // when what that scene's end sets off asks for its speakers)
                let last = matches!(had.steps.get(c.3), None | Some(dhcook::format::KDialogStep::End));
                let over = last && self.conv_soiree.get(&c.0).is_some_and(|ops| !ops.iter().any(|op| self.latent.iter().any(|l| matches!(l, Latent::Interp { op: o, .. } if o == op))));
                if over || self.conv_ending.contains(&c.0) || !self.needed(c.0, had).iter().chain(self.conv_partner.get(&c.0)).any(|a| needs.contains(a)) {
                    continue;
                }
                if had.rank >= cv.rank {
                    if self.trace {
                        info!("kismet: conversation {} can't be had: {} ranks {} against {}", cv.label, had.label, had.rank, cv.rank);
                    }
                    return;
                }
                taken.push(c.0);
            }
            self.convs.retain(|c| !taken.contains(&c.0));
            for a in taken {
                self.interrupt_scenes(a);
            }
        }
        self.conv_ending.remove(&actor);
        self.walked_away.remove(&actor);
        self.conv_partner.remove(&actor);
        // (the speaker taken by the new one: the old one's soiree no longer holds anything)
        self.conv_soiree.remove(&actor);
        let busy = self.busy(actor);
        let down = self.speaker_down(actor);
        self.conv_busy.insert(actor, (busy, down));
        if let Some(c) = self.g.dialog_trees.get(tree).and_then(|t| t.conversations.get(conv as usize)) {
            self.fired_convs.insert(c.path.clone());
            if self.trace {
                info!("kismet: conversation {} ({})", c.label, self.g.dialog_trees[tree].path);
            }
        }
        self.convs.retain(|c| c.0 != actor);
        self.convs.push((actor, tree, conv as usize, 0, 0.0));
    }

    /// The conversation a Kismet input leads to through a tree's hooks (else one labelled
    /// after it).
    fn enter_tree(&mut self, tree: usize, input: &str) -> Option<u32> {
        let g = self.g.clone();
        let t = g.dialog_trees.get(tree)?;
        let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_ascii_lowercase();
        let want = norm(input);
        for (ni, n) in t.nodes.iter().enumerate() {
            let dhcook::format::KDialogNodeKind::Hook { hook, inputs, .. } = &n.kind else { continue };
            if hook != "DDH_KISMET_ACTIVATED" {
                continue;
            }
            let Some(k) = inputs.iter().position(|i| norm(i) == want) else { continue };
            let out = n.outs.get(k).copied().unwrap_or(-1);
            let out = if out < 0 { n.outs.iter().copied().find(|o| *o >= 0).unwrap_or(-1) } else { out };
            if let Some(c) = self.walk_tree(tree, out, 0) {
                return Some(c);
            }
            let _ = ni;
        }
        // (one by its label, but not one its speaker can't take part in now)
        let by_label = t.conversations.iter().position(|c| norm(&c.label) == want)?;
        let barred = self.walk_speaker.is_some_and(|a| self.barred(a, &t.conversations[by_label], None));
        (!barred).then_some(by_label as u32)
    }

    /// The nodes a walk would visit (for tracing), without side effects.
    fn trace_walk(&self, tree: usize, node: i32, depth: u32) -> Vec<String> {
        let Some(n) = (node >= 0 && depth < 12).then(|| self.g.dialog_trees.get(tree).and_then(|t| t.nodes.get(node as usize))).flatten() else { return Vec::new() };
        let mut out = vec![format!("{:?}", n.kind)];
        for o in n.outs.iter().filter(|o| **o >= 0).take(2) {
            out.extend(self.trace_walk(tree, *o, depth + 1).into_iter().map(|s| format!("  {s}")));
        }
        out
    }

    /// Follow a tree's graph from a node to the conversation it picks now.
    fn walk_tree(&mut self, tree: usize, node: i32, depth: u32) -> Option<u32> {
        use dhcook::format::KDialogNodeKind as K;
        if node < 0 || depth > 40 {
            return None;
        }
        let g = self.g.clone();
        let t = g.dialog_trees.get(tree)?;
        let n = t.nodes.get(node as usize)?;
        let out = |i: usize| n.outs.get(i).copied().unwrap_or(-1);
        let linked: Vec<i32> = n.outs.iter().copied().filter(|o| *o >= 0).collect();
        match &n.kind {
            K::Conversation(c) => {
                let cv = t.conversations.get(*c as usize)?;
                // it can't start: played once already, the player fighting
                // (`m_bNotWhenPlayerIsInCombat`), away (`m_bPlayerMustBeNear`) or its speaker
                // down
                let speaker = self.walk_speaker;
                let away = cv.near.zip(speaker).is_some_and(|(r, a)| !self.player_near(a, r));
                let down = speaker.is_some_and(|a| self.speaker_down(a) || self.barred(a, cv, None));
                (!(cv.once && self.fired_convs.contains(&cv.path) || cv.not_in_combat && self.player_combat || away || down)).then_some(*c)
            }
            // (the nodes' outputs are the negative one first: a flag unset, a conversation not
            // had yet — the Regent's "Three days late" plays once, the letter is given once)
            K::StoryFlag(f) => {
                let set = self.flag(f);
                self.walk_tree(tree, out(if set { 1 } else { 0 }), depth + 1)
            }
            K::SetStoryFlag(f) => {
                self.flags.insert(f.clone(), true);
                self.walk_tree(tree, out(0), depth + 1)
            }
            K::Fired(p) => {
                let fired = self.fired_convs.contains(p);
                self.walk_tree(tree, out(if fired { 1 } else { 0 }), depth + 1)
            }
            K::TimeLimit(s) => {
                let key = (tree, node as u32);
                let recent = self.node_time.get(&key).is_some_and(|t0| self.time - t0 < *s);
                if recent {
                    self.walk_tree(tree, out(1), depth + 1)
                } else {
                    // (counted once something comes of it)
                    let c = self.walk_tree(tree, out(0), depth + 1)?;
                    self.node_time.insert(key, self.time);
                    Some(c)
                }
            }
            K::Branch(b) => {
                let (k, key, st) = self.pick_branch(b, self.walk_speaker.unwrap_or(u32::MAX), (tree, usize::MAX, node as usize), false)?;
                let c = self.walk_tree(tree, out(k), depth + 1)?;
                // (kept only when it leads to a conversation, as the original's pending state
                // is committed when one starts)
                self.branches.insert(key, st);
                Some(c)
            }
            K::Remote(name) => {
                // the speaker's dialogue outputs first (the Empress's "Give_Letter"), else a
                // level remote event
                if !self.dialog_output(self.walk_speaker, Some(tree), name) {
                    for ev in self.remote.get(&name.to_ascii_lowercase()).cloned().unwrap_or_default() {
                        self.event(ev, 0, None);
                    }
                }
                self.walk_tree(tree, out(0), depth + 1)
            }
            K::Darkness(level) => self.walk_tree(tree, out(darkness_branch(self.darkness, *level)), depth + 1),
            K::Fallback => {
                self.walk_fallback = true;
                None
            }
            K::Hook { .. } | K::Pass => linked.into_iter().find_map(|o| self.walk_tree(tree, o, depth + 1)),
        }
    }

    /// The player near a speaker: its tree's approach hooks as they come within their
    /// distances, and its loiter hooks as they stay (`DDH_PLAYER_APPROACHES`,
    /// `DDH_PLAYER_LOITERS` and their `_RADIAL` forms). Each is watched all the time; one
    /// that fires while its speaker is talking is lost.
    fn proximity_hooks(&mut self) {
        use dhcook::format::{KDialogNodeKind, KHookPoll};
        let Some(player) = self.player_pos else { return };
        let g = self.g.clone();
        // (the level's own trees for the characters first: a hook one of them has is asked of the
        // everyday tree only where its walk gives way to it, `DisConv_TryFallbackTree`)
        let mut speakers: Vec<(u32, bool, usize)> = self.level_tree.iter().map(|(a, t)| (*a, false, *t)).chain(self.speaker_tree.iter().map(|(a, t)| (*a, true, *t))).collect();
        speakers.sort_unstable();
        let mut had: HashSet<(u32, &str)> = HashSet::new();
        for (actor, everyday, tree) in speakers {
            // (where its characters stand, else the dialogue actor itself)
            let mut at = self.speaker_at(actor);
            if at.is_empty() && self.g.actors.get(actor as usize).is_some_and(|a| a.spawner.is_none()) {
                at.extend(self.speaker_pos.get(&actor).copied());
            }
            if at.is_empty() {
                continue;
            }
            let d = at.iter().map(|p| p.distance(player)).fold(f32::MAX, f32::min);
            let flat = at.iter().map(|p| p.xz().distance(player.xz())).fold(f32::MAX, f32::min);
            let mut talking = self.convs.iter().any(|c| c.0 == actor);
            let Some(t) = g.dialog_trees.get(tree) else { continue };
            for (ni, n) in t.nodes.iter().enumerate() {
                let KDialogNodeKind::Hook { hook, poll: Some(poll), .. } = &n.kind else { continue };
                if everyday && had.contains(&(actor, hook.as_str())) {
                    continue;
                }
                let key = (actor, ni as u32 | if everyday { 0 } else { 1 << 31 });
                let out = match poll {
                    KHookPoll::Distance(edges) if hook.starts_with("DDH_PLAYER_APPROACHES") => {
                        let linked = [0, 1, 2].map(|i| n.outs.get(i).is_some_and(|o| *o >= 0));
                        approach_band(self.hook_dist.entry(key).or_insert(f32::MAX), d, *edges, linked)
                    }
                    KHookPoll::Loiter { radius, min, max } if hook.starts_with("DDH_PLAYER_LOITERS") => {
                        let now = self.time;
                        self.hook_loiter.entry(key).or_default().update(now, flat, *radius, *min, *max).then_some(0)
                    }
                    // looked at long enough from near enough: that target's output, once until
                    // the look breaks
                    KHookPoll::LookAt { radius, targets } if hook.starts_with("DDH_PLAYER_LOOKAT") => {
                        // (Corvo within its reach of the speaker, across the ground; of the targets
                        // within their angles of his view, the nearest its line: as roshan's
                        // r614/blink research decoded `DisConv_Hook_PlayerLookAt`)
                        let looked = self.player_view.filter(|_| flat < *radius).and_then(|(eye, fwd)| {
                            targets
                                .iter()
                                .enumerate()
                                .filter_map(|(i, (name, angle, _))| {
                                    // (of its name, the nearest: the sublevels repeat names)
                                    let place = |a: &dhcook::format::KActor| a.spawner.and_then(|s| self.npc_pos.get(&s).copied()).unwrap_or(Vec3::from(a.position));
                                    let at = g.actors.iter().filter(|a| a.name == *name).map(place).min_by(|x, y| x.distance(eye).total_cmp(&y.distance(eye)))?;
                                    let off = (at - eye).normalize_or_zero().dot(fwd).clamp(-1.0, 1.0).acos().to_degrees();
                                    (off < *angle).then_some((i, off))
                                })
                                .min_by(|a, b| a.1.total_cmp(&b.1))
                                .map(|(i, _)| i)
                        });
                        let mut w = self.hook_look.remove(&key);
                        if self.trace && w.map(|w| w.0) != looked {
                            info!("kismet: {hook} ({}) looked at {looked:?} from {flat:.1} m (reach {radius:.1})", t.path);
                        }
                        let fired = look_watch(&mut w, looked, self.time, |i| targets.get(i).map(|t| t.2).unwrap_or(2.0));
                        if let Some(w) = w {
                            self.hook_look.insert(key, w);
                        }
                        fired
                    }
                    _ => None,
                };
                if !everyday {
                    had.insert((actor, hook.as_str()));
                }
                let Some(k) = out.filter(|_| !talking) else { continue };
                self.walk_fallback = false;
                if self.trace {
                    info!("kismet: {hook} ({}) output {k} at {d:.1} m ({flat:.1} m across)", t.path);
                }
                self.walk_speaker = Some(actor);
                if let Some(c) = self.walk_tree(tree, n.outs.get(k).copied().unwrap_or(-1), 0) {
                    self.start_conversation(actor, tree, c);
                    talking = true;
                } else if self.walk_fallback {
                    had.remove(&(actor, hook.as_str()));
                }
            }
        }
    }

    /// A conversation we can't play has ended: fire the dialogue actor's outcome that
    /// best matches ("<input>..Done/Finished", else any Done/Finished, else the first).
    fn dialog_finished(&mut self, actor: u32, input: &str) {
        let evs: Vec<u32> = self
            .events_of
            .get(&actor)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|&e| self.g.ops[e as usize].class == "DisSeqEvent_DialogOutputs")
            .collect();
        let input = input.to_ascii_lowercase();
        let ends = |d: &str| (d.contains("done") || d.contains("finish") || d.contains("end")) && !d.contains("couldn") && !d.contains("fail");
        for ev in evs {
            let outs: Vec<String> = self.g.ops[ev as usize].outputs.iter().map(|o| o.desc.to_ascii_lowercase()).collect();
            let pick = outs
                .iter()
                .position(|d| !input.is_empty() && d.contains(&input) && ends(d))
                .or_else(|| outs.iter().position(|d| ends(d)))
                .or(if outs.len() == 1 { Some(0) } else { None });
            if let Some(i) = pick {
                self.event(ev, i, None);
            }
        }
    }

    /// Advance timers and latent actions.
    /// The scripts' runtime state, for save games.
    pub fn save_state(&self) -> VmSave {
        VmSave {
            ops: self.st.len(),
            vals: self.vals.clone(),
            st: self.st.clone(),
            queue: self.queue.iter().copied().collect(),
            timers: self.timers.clone(),
            latent: self.latent.clone(),
            go_tos: self.go_tos.iter().map(|(op, who)| (*op, who.clone())).collect(),
            min_health: self.min_health.clone(),
            conv_soiree: self.conv_soiree.clone(),
            conv_ending: self.conv_ending.iter().copied().collect(),
            walked_away: self.walked_away.iter().copied().collect(),
            pins_pulled: self.pins_pulled.clone(),
            highlights: self.highlights.iter().copied().collect(),
            input_off: self.input_off,
            branches: self.branches.iter().map(|(k, b)| (*k, b.clone())).collect(),
            node_time: self.node_time.iter().map(|(k, t)| (*k, *t)).collect(),
            touch_follow: self.touch_follow.clone(),
            touch_ride: self.touch_ride.clone(),
            flags: self.flags.clone(),
            objectives: self.objectives.clone(),
            tasks: self.tasks.clone(),
            travel: self.travel.clone(),
            convs: self.convs.clone(),
            conv_partner: self.conv_partner.clone(),
            time: self.time,
            interp_pos: self.interp_pos.clone(),
            events_of: self.events_of.clone(),
            touching: self.touching.iter().copied().collect(),
            fired_convs: self.fired_convs.iter().cloned().collect(),
            labels: self.labels.iter().cloned().collect(),
            inert: Some(self.inert.clone()),
            task_targets: self.task_targets.clone(),
            scripted_locked: Some(self.scripted_locked.iter().copied().collect()),
            usables_off: self.usables_off.iter().copied().collect(),
            moved: self.moved.iter().map(|(a, p)| (*a, p.to_array())).collect(),
            gone: self.gone.iter().copied().collect(),
            squad_total: Some(self.squad_total.clone()),
            task_vanish: self.task_vanish.clone(),
            switches: Some((self.switches.clone(), self.wheel_off, false)),
            music_box: self.music_box.clone(),
            spawn_props: self.spawn_props.clone(),
            joints_broken: self.joints_broken.iter().cloned().collect(),
            tower_shots: self.tower_shots.clone(),
            tower_cmds: self.tower_cmds.clone(),
            tutorials_seen: self.tutorials_seen.iter().copied().collect(),
            tutorials_up: self.tutorials_up.iter().map(|(op, up)| (*op, up.0, up.1.is_finite().then_some(up.1))).collect(),
            marker_flips: self.marker_flips.iter().cloned().collect(),
            arms_mesh: self.arms_mesh.clone(),
            saving_off: self.saving_off,
            item_triggers: self.item_triggers.clone(),
            collision: self.collision.clone(),
        }
    }

    /// Whether an objective's tasks show their markers: its `m_bShowHUDMarkers`, as the
    /// journal's toggle left it (`OnToggleHUDMarker` flips the objective's own flag).
    pub fn objective_markers(&self, o: &dhcook::format::KObjective) -> bool {
        !o.no_markers != self.marker_flips.contains(&o.path)
    }

    /// The journal turns an objective's markers the other way; whether they show now.
    pub fn toggle_objective_markers(&mut self, path: &str) -> bool {
        if !self.marker_flips.remove(path) {
            self.marker_flips.insert(path.to_string());
        }
        let g = self.g.clone();
        g.objectives.iter().find(|o| o.path == path).is_some_and(|o| self.objective_markers(o))
    }

    /// Restore a saved state (of the same cooked scripts).
    pub fn restore_state(&mut self, s: VmSave) -> bool {
        if s.ops != self.st.len() || s.vals.len() != self.vals.len() {
            return false;
        }
        self.vals = s.vals;
        self.st = s.st;
        self.queue = s.queue.into_iter().collect();
        self.timers = s.timers;
        self.latent = s.latent;
        self.flags = s.flags;
        self.objectives = s.objectives;
        self.tasks = s.tasks;
        self.task_targets = s.task_targets;
        // (older saves: as the level starts them)
        if let Some(l) = s.scripted_locked {
            self.scripted_locked = l.into_iter().collect();
        }
        self.usables_off = s.usables_off.into_iter().collect();
        self.moved = s.moved.into_iter().map(|(a, p)| (a, Vec3::from(p))).collect();
        self.gone = s.gone.into_iter().collect();
        self.squads_back = s.squad_total;
        self.restored = true;
        self.task_vanish = s.task_vanish;
        self.travel = s.travel;
        self.convs = s.convs;
        self.conv_partner = s.conv_partner;
        self.time = s.time;
        self.interp_pos = s.interp_pos;
        self.events_of = s.events_of;
        self.touching = s.touching.into_iter().collect();
        self.fired_convs = s.fired_convs.into_iter().collect();
        self.labels = s.labels.into_iter().collect();
        if let Some((sw, wheel, _)) = s.switches {
            self.switches = sw;
            self.wheel_off = wheel;
        }
        self.music_box = s.music_box;
        self.spawn_props = s.spawn_props;
        self.joints_broken = s.joints_broken.into_iter().collect();
        self.tower_shots = s.tower_shots;
        self.tower_cmds = s.tower_cmds;
        self.tutorials_seen = s.tutorials_seen.into_iter().collect();
        self.tutorials_up = s.tutorials_up.into_iter().map(|(op, at, until)| (op, (at, until.unwrap_or(f32::INFINITY)))).collect();
        self.marker_flips = s.marker_flips.into_iter().collect();
        self.arms_mesh = s.arms_mesh;
        self.saving_off = s.saving_off;
        // (older saves: the triggers as the level starts them)
        self.item_triggers.extend(s.item_triggers);
        // (the collision the scripts set, put back on what it was set on)
        self.collision = s.collision;
        for (a, ct) in &self.collision {
            self.ai_fx.push(crate::script_world::AiFx::Collision { targets: vec![Val::Actor(*a)], kind: ct.clone() });
        }
        self.min_health = s.min_health;
        self.conv_soiree = s.conv_soiree;
        self.conv_ending = s.conv_ending.into_iter().collect();
        self.walked_away = s.walked_away.into_iter().collect();
        self.pins_pulled = s.pins_pulled;
        self.highlights = s.highlights.into_iter().collect();
        self.input_off = s.input_off;
        self.branches = s.branches.into_iter().collect();
        self.node_time = s.node_time.into_iter().collect();
        self.touch_follow = s.touch_follow;
        self.touch_ride = s.touch_ride;
        // (those on their way sent again)
        let ops = self.g.ops.len() as u32;
        for (op, who) in s.go_tos.into_iter().filter(|(op, _)| *op < ops) {
            self.send(op, who);
        }
        if let Some(i) = s.inert {
            self.inert = i;
        }
        self.convs.retain(|c| self.g.dialog_trees.get(c.1).is_some_and(|t| c.2 < t.conversations.len()));
        self.effects.clear();
        // (what the scripts had destroyed is destroyed again)
        let gone: Vec<u32> = self.gone.iter().copied().collect();
        self.effects.extend(gone.into_iter().map(|a| Effect::Destroy(Val::Actor(a))));
        self.npc_seen.clear();
        true
    }

    /// A map's kept state put back on a return to it (`DisSeqAct_SaveLevelState`): its own
    /// scripts as they were, the story so far (flags, objectives, tasks, the campaign's
    /// scripts, the travel destination, the switches) as it is now.
    pub fn restore_level_state(&mut self, s: VmSave) -> bool {
        let (flags, objectives, tasks, task_targets, travel, switches) =
            (self.flags.clone(), self.objectives.clone(), self.tasks.clone(), self.task_targets.clone(), self.travel.clone(), self.switches.clone());
        let task_vanish = self.task_vanish.clone();
        let marker_flips = self.marker_flips.clone();
        let campaign = self.campaign_state();
        if !self.restore_state(s) {
            return false;
        }
        self.flags = flags;
        self.objectives = objectives;
        self.tasks = tasks;
        self.task_targets = task_targets;
        self.task_vanish = task_vanish;
        self.marker_flips = marker_flips;
        self.travel = travel;
        self.switches = switches;
        if let Some((vals, st)) = campaign {
            self.restore_campaign(&vals, &st);
        }
        true
    }

    /// A level's state put back (a save loaded, a kept map returned to): its
    /// `SeqEvent_LevelLoaded`s fire "State Restored" (output 3), their counts reset, as the
    /// original does after restoring (found by roshan's r614/blink research).
    pub fn level_restored(&mut self) {
        let loaded: Vec<u32> = (0..self.g.ops.len() as u32).filter(|&i| self.g.ops[i as usize].class == "SeqEvent_LevelLoaded" && self.g.ops[i as usize].outputs.len() > 3).collect();
        for i in loaded {
            self.st[i as usize].fired = 0;
            self.event(i, 3, None);
        }
        self.pump();
    }

    /// The mission statistics screen of a `DisSeqAct_ShowMissionStats` was closed.
    /// An actor's event of a class, its first output, the player its instigator (a tentacle's
    /// spot's `SeqEvent_Death`).
    pub fn actor_event_pub(&mut self, actor: u32, class: &str) {
        self.actor_event(actor, &[class], OutSel::Index(0), Some(Val::Player));
        self.pump();
    }

    /// Every event of a class with no actor of its own (`DisDLC07SeqEvent_GrabbedByTentacle`).
    pub fn global_event(&mut self, class: &str) {
        for ev in class_ops(&self.g, class) {
            self.event(ev, 0, Some(Val::Player));
        }
        self.pump();
    }

    /// Whether a physics volume's actor collides now: as the scripts last set it
    /// (`SeqAct_ChangeCollision`), else as the level starts it (`off`).
    pub fn collides(&self, actor: u32, off: bool) -> bool {
        self.collision.get(&actor).map_or(!off, |ct| ct != "COLLIDE_NoCollision")
    }

    /// Whether a blocking volume's actor blocks the player now: as the scripts last set its
    /// collision (`collision_blocks`), else as the level starts it.
    pub fn blocks(&self, actor: u32, off: bool) -> bool {
        self.collision.get(&actor).map_or(!off, |ct| collision_blocks(ct))
    }

    /// Whether a trigger used with something carried is on (`item_triggers`).
    pub fn item_on(&self, actor: u32) -> bool {
        self.item_triggers.get(&actor).copied().unwrap_or(true)
    }

    /// A trace answered (`SeqAct_Trace`): its distance (Unreal units), and "Obstructed" or
    /// "Not Obstructed".
    pub fn trace_done(&mut self, op: u32, obstructed: bool, distance: f32) {
        self.write(op, "Distance", Val::Float(distance * 100.0));
        match self.output_index(op, if obstructed { "Obstructed" } else { "Not Obstructed" }) {
            Some(i) => self.fire(op, i),
            None => self.fire(op, 0),
        }
        self.pump();
    }

    /// A store's op told what happened in it (`DisSeqAct_OpenCraftsmanStore`: an item's
    /// `m_OutputLinkOnPurchase`, "Exit Store"), where it has that output.
    pub fn store_output(&mut self, op: u32, desc: &str) {
        if (op as usize) >= self.g.ops.len() {
            return;
        }
        if let Some(i) = self.output_index(op, desc) {
            self.fire(op, i);
            self.pump();
        }
    }

    pub fn stats_closed(&mut self, op: u32) {
        match self.output_index(op, "Closed") {
            Some(i) => self.fire(op, i),
            None => self.fire(op, 0),
        }
        self.pump();
    }

    /// The campaign part's state (variables and op states), to carry into the next map.
    pub fn campaign_state(&self) -> Option<(Vec<Val>, Vec<OpState>)> {
        let (oo, vo) = self.campaign?;
        Some((self.vals[vo as usize..].to_vec(), self.st[oo as usize..].to_vec()))
    }

    fn restore_campaign(&mut self, vals: &[Val], st: &[OpState]) {
        let Some((oo, vo)) = self.campaign else { return };
        if vals.len() == self.vals.len() - vo as usize {
            self.vals[vo as usize..].clone_from_slice(vals);
        }
        if st.len() == self.st.len() - oo as usize {
            self.st[oo as usize..].clone_from_slice(st);
        }
    }

    /// Fire the level scripts' remote events of this name (as SeqAct_ActivateRemoteEvent).
    /// Where something is now: a character (by its spawner's actor), an actor, Corvo.
    pub fn position_of(&self, v: &Val) -> Option<Vec3> {
        match v {
            Val::Player => self.player_pos,
            Val::Actor(a) => self
                .spawner_actor
                .iter()
                .find(|(_, x)| **x == *a)
                .and_then(|(s, _)| self.npc_pos.get(s).copied())
                .or_else(|| self.moved.get(a).copied())
                .or_else(|| self.g.actors.get(*a as usize).map(|x| Vec3::from(x.position))),
            Val::List(l) => l.iter().find_map(|x| self.position_of(x)),
            _ => None,
        }
    }

    /// Activates an op's input (testing: `kop OP [INPUT]`).
    /// Raise the challenge's events (`DisSeqEvent_DLC05_Challenge`: Started 0, Ended 1,
    /// Failed 2, Reset 3).
    /// Whether the scripts have an op of a class.
    pub fn has_op_class(&self, class: &str) -> bool {
        self.g.ops.iter().any(|o| o.class == class)
    }

    pub fn challenge_event(&mut self, out: usize) {
        for i in 0..self.g.ops.len() {
            if self.g.ops[i].class == "DisSeqEvent_DLC05_Challenge" {
                self.event(i as u32, out, None);
            }
        }
    }

    /// The player died in a challenge (`DisSeqEvent_DLC05_PlayerDeath` "Died"): whether the
    /// scripts take it from here.
    pub fn challenge_death(&mut self) -> bool {
        let mut any = false;
        for i in 0..self.g.ops.len() {
            if self.g.ops[i].class == "DisSeqEvent_DLC05_PlayerDeath" && !self.is_inert(i as u32) {
                any |= self.event(i as u32, 0, None);
            }
        }
        any
    }

    /// The challenge's opening, which the game plays itself: the level's matinee nothing in the
    /// scripts starts (the briefing's fly-through, its dialogue).
    pub fn challenge_intro(&mut self) -> usize {
        let intros: Vec<u32> = (0..self.g.ops.len() as u32)
            .filter(|&i| matches!(self.g.ops[i as usize].class.as_str(), "SeqAct_Interp" | "DisSeqAct_DLC05_Interp") && self.linked_inputs[i as usize] == 0 && !self.is_inert(i))
            .collect();
        for &i in &intros {
            self.activate_op(i, 0);
        }
        intros.len()
    }

    pub fn activate_op(&mut self, op: u32, input: u32) {
        if (op as usize) < self.g.ops.len() {
            self.activate(op, input, false);
        }
    }

    pub fn remote_event(&mut self, name: &str) {
        for ev in self.remote.get(&name.to_ascii_lowercase()).cloned().unwrap_or_default() {
            self.event(ev, 0, None);
        }
    }

    /// A menu movie's `fscommand` (its map's `GFxEvent_FSCommand`s of that name: a story pack's
    /// front end's `ToNewGameScreen1`, `SetDifficultyCameraAngle2`).
    pub fn fs_command(&mut self, name: &str) {
        let g = self.g.clone();
        let evs: Vec<u32> = g
            .ops
            .iter()
            .enumerate()
            .filter(|(_, o)| o.class == "GFxEvent_FSCommand" && matches!(o.props.get("FSCommand"), Some(KVal::Str(s)) if s.eq_ignore_ascii_case(name)))
            .map(|(i, _)| i as u32)
            .collect();
        for ev in evs {
            self.event(ev, 0, None);
        }
    }

    /// An op asks these spawners for their characters (`DisSeqAct_StartSpawn`).
    fn ask_spawns(&mut self, op: u32, spawners: &[u32]) {
        let unseen = self.g.ops[op as usize].props.get("m_bSpawnEvenIfVisible") == Some(&KVal::Bool(false));
        self.effects.extend(spawners.iter().map(|&spawner| Effect::Spawn { spawner, op, unseen }));
    }

    /// How a character an op asked for came out: there, or refused.
    pub fn spawn_outcome(&mut self, op: Option<u32>, spawner: u32, came: bool) {
        let mine = self.latent.iter_mut().find_map(|l| match l {
            Latent::Spawn { op: o, waiting: Some(w), came, .. } if Some(*o) == op && w.contains(&spawner) => Some((w, came)),
            _ => None,
        });
        if let Some((waiting, told)) = mine {
            if let Some(i) = waiting.iter().position(|s| *s == spawner) {
                waiting.remove(i);
            }
            told[!came as usize] = true;
        }
    }

    /// Whether the scripts play a distractor's scene along with its character (its Start event
    /// on a `SeqAct_Interp`).
    pub fn plays_distraction(&self, name: &str, at: Vec3) -> bool {
        let d = |a: &dhcook::format::KActor| Vec3::from(a.position).distance_squared(at);
        let Some((a, _)) = self.g.actors.iter().enumerate().filter(|(_, a)| a.name == name).min_by(|x, y| d(x.1).total_cmp(&d(y.1))) else { return false };
        let ops = |i: &u32| &self.g.ops[*i as usize];
        self.events_of.get(&(a as u32)).is_some_and(|evs| {
            evs.iter().map(ops).any(|o| o.class == "DisSeqEvent_Distracted" && o.outputs.first().is_some_and(|out| out.links.iter().any(|l| ops(&l.0).class == "SeqAct_Interp")))
        })
    }

    /// Matinees playing now: (op, cooked matinee, position, actors bound per group).
    pub fn matinees(&self) -> Vec<(u32, u32, f32, &[(u32, Vec<u32>)])> {
        self.latent
            .iter()
            .filter_map(|l| match l {
                Latent::Interp { op, t, matinee: Some(m), binds, .. } => Some((*op, *m, *t, binds.as_slice())),
                _ => None,
            })
            .collect()
    }

    /// The matinees of the conversations that hold Corvo (`DisConv_Soiree` in one marked
    /// `m_bIsBlocking_Player`: the only ones the original's skip looks for, 0x00CA96C0).
    fn held_scenes(&self) -> HashSet<u32> {
        let holds = |c: &(u32, usize, usize, usize, f32)| self.g.dialog_trees.get(c.1).and_then(|t| t.conversations.get(c.2)).is_some_and(|cv| cv.blocking_player);
        self.convs.iter().filter(|c| holds(c)).filter_map(|c| self.conv_soiree.get(&c.0)).flatten().copied().collect()
    }

    /// Whether a playing matinee can be skipped (0x00612950): one of those, or one with director
    /// cuts (ours: the original plays those out), not marked `m_bIsSkippable` false, more than
    /// `SKIP_END` from its end.
    fn skips(&self, l: &Latent, held: &HashSet<u32>) -> bool {
        let Latent::Interp { op, t, len, rate, matinee: Some(m), .. } = l else { return false };
        *rate > 0.0
            && *t < *len - SKIP_END
            && !matches!(self.g.ops[*op as usize].props.get("m_bIsSkippable"), Some(KVal::Bool(false)))
            && (held.contains(op) || self.g.matinees.get(*m as usize).is_some_and(|m| !m.cuts.is_empty()))
    }

    /// Whether a conversation holds Corvo (`m_bIsBlocking_Player`: `StatePlayerMasterInDialog`), and
    /// if so whether he keeps the body he carries. One breaking off lets him go.
    pub fn holds_player(&self) -> Option<bool> {
        self.convs.iter().filter(|c| !self.conv_ending.contains(&c.0)).find_map(|c| {
            let cv = self.g.dialog_trees.get(c.1)?.conversations.get(c.2)?;
            (cv.blocking_player && (c.3 < cv.steps.len() || c.4 > 0.0)).then_some(cv.carries_body)
        })
    }

    /// Whether a conversation that holds Corvo plays its scene.
    pub fn held_scene(&self) -> bool {
        !self.held_scenes().is_empty()
    }

    /// Whether a scene that can be skipped is playing.
    pub fn can_skip(&self) -> bool {
        let held = self.held_scenes();
        self.latent.iter().any(|l| self.skips(l, &held))
    }

    /// Skip the playing cut-scenes to just before their end (`SKIP_END`, played out as the view
    /// comes back from black).
    /// (Not one marked unskippable, `m_bIsSkippable` false. Skipped, a scene's `OnSkipWhole` fires:
    /// what its scripts clear away when it is skipped, the Hound Pits' loyalists' props and their
    /// music; before, it was left as the scene's end left it.)
    /// The lines they had under way, to be broken off: what is said, and its sound.
    pub fn skip_cinematics(&mut self) -> Vec<(String, String)> {
        let mut said = Vec::new();
        let g = self.g.clone();
        let held = self.held_scenes();
        let which: Vec<bool> = self.latent.iter().map(|l| self.skips(l, &held)).collect();
        let mut skipped = Vec::new();
        for (l, _) in self.latent.iter_mut().zip(which).filter(|(_, w)| *w) {
            if let Latent::Interp { op, t, len, matinee: Some(m), .. } = l {
                let from = *t;
                *t = (*len - SKIP_END).max(0.0);
                skipped.push((*op, *m, from, *t));
            }
        }
        for (op, m, from, to) in skipped {
            // (the event keys jumped over fire where their track says a jump forward fires them,
            // `bFireEventsWhenJumpingForwards`: the Outsider's dream's platforms shown; its sounds
            // and lines don't play)
            for gr in &g.matinees[m as usize].groups {
                for tr in &gr.tracks {
                    if let dhcook::format::KTrack::Dialog(lines) = tr {
                        said.extend(lines.iter().filter(|(k, event, _)| *k <= from && *k + crate::audio::event_length(event).unwrap_or(4.0) > from).map(|(_, event, text)| (text.clone(), event.clone())));
                    }
                    let keys = match tr {
                        dhcook::format::KTrack::Event(keys) => Some(keys),
                        dhcook::format::KTrack::EventFlags(keys, [_, _, true]) => Some(keys),
                        _ => None,
                    };
                    if let Some(keys) = keys {
                        for (k, name) in keys {
                            if *k > from && *k <= to {
                                self.fire_desc(op, name);
                            }
                        }
                    }
                }
            }
            if let Some(i) = self.output_index(op, "OnSkipWhole") {
                self.fire(op, i);
            }
        }
        said
    }

    fn tick(&mut self, dt: f32) {
        self.tick_dilated(dt, 1.0, 1.0);
    }

    /// One step of `dt` real seconds with the world's time scale and Corvo's own (bent time,
    /// slow motion): the ops' delays, playing matinees, timed ops and their links' delays go at
    /// the world's pace, or at his where the op (a link's: the op it leads to) is
    /// `m_bAlwaysOutOfBendTime` (as roshan's r614/blink research decoded the sequence's tick,
    /// 0x00700740: an unflagged op's time the world's dilation, a flagged one's the player's).
    fn tick_dilated(&mut self, dt: f32, world: f32, own: f32) {
        self.proximity_hooks();
        let g = self.g.clone();
        let op_dt = |op: u32| dt * if out_of_bend(&g, op) { own } else { world };
        self.time += dt;
        // DH_INTERP_LOG: the matinees running, once a second
        if std::env::var("DH_INTERP_LOG").is_ok() && (self.time - dt).floor() != self.time.floor() {
            for l in &self.latent {
                if let Latent::Interp { op, t, len, rate, paused, .. } = l {
                    info!("kismet: interp {}#{op} t={t:.1}/{len:.1} rate {rate} paused {paused}", self.g.ops[*op as usize].name);
                }
            }
        }
        self.tick_conversations(dt);
        let mut due = Vec::new();
        self.timers.retain_mut(|t| {
            t.0 -= op_dt(t.1);
            if t.0 <= 0.0 {
                due.push((t.1, t.2));
                false
            } else {
                true
            }
        });
        for d in due {
            self.activate(d.0, d.1, false);
        }
        let mut done: Vec<(u32, usize)> = Vec::new();
        let mut dialogs: Vec<(u32, String)> = Vec::new();
        let mut swung: Vec<(u32, bool)> = Vec::new();
        let mut interps_done = false;
        let mut named_outputs: Vec<(u32, String)> = Vec::new();
        let mut sounds: Vec<(String, Option<u32>)> = Vec::new();
        let mut ended: Vec<(u32, f32)> = Vec::new();
        let mut skipped = false;
        let mut subtitles: Vec<(String, f32)> = Vec::new();
        let paused: Vec<bool> = self.st.iter().map(|s| s.paused).collect();
        let calls = std::mem::take(&mut self.calls);
        let holds = std::mem::take(&mut self.holds);
        let mut left: Vec<(u32, u8)> = Vec::new();
        let leads = std::mem::take(&mut self.leads);
        let mut ask_again: Vec<(u32, u32)> = Vec::new();
        self.latent.retain_mut(|l| match l {
            Latent::Delay { op, left } => {
                if !paused[*op as usize] {
                    *left -= op_dt(*op);
                }
                if *left <= 0.0 {
                    done.push((*op, 0));
                    false
                } else {
                    true
                }
            }
            Latent::Interp { op, t, len, rate, looping, paused, matinee, binds, released, loops } => {
                if *paused {
                    return true;
                }
                // a scene breaks off when one of its characters is called to something more
                // pressing, or struck, or down (a guard at his smoke hears Daud): `Interrupted`
                if let Some(m) = matinee.and_then(|m| g.matinees.get(m as usize)) {
                    if scene_broken(&g, *op, m, binds, &calls) {
                        if std::env::var("DH_KISMET_TRACE").is_ok() {
                            let who: Vec<_> = binds.iter().flat_map(|b| &b.1).filter_map(|a| Some((g.actors.get(*a as usize)?.name.clone(), *calls.get(a)?))).collect();
                            info!("kismet: scene {}#{op} breaks off at {t:.1}: {who:?}", g.ops[*op as usize].name);
                        }
                        // (its things hidden, or let fall)
                        left.extend(m.groups.iter().enumerate().filter(|(_, gr)| gr.left > 0).flat_map(|(gi, gr)| binds.iter().filter(move |b| b.0 == gi as u32).flat_map(|b| &b.1).map(|a| (*a, gr.left))));
                        ended.push((*op, *t));
                        done.push((*op, 2));
                        interps_done = true;
                        return false;
                    }
                }
                let prev = *t;
                *t = (*t + op_dt(*op) * *rate).clamp(0.0, *len);
                // (held for one still on its way)
                if let Some(h) = holds.get(op).filter(|h| *rate > 0.0 && prev <= **h) {
                    *t = t.min(*h);
                }
                // (a distraction's: where its character is in it)
                let led = (!leads.is_empty() && matches!(g.ops[*op as usize].props.get("m_AIBehaviorPriority"), Some(KVal::Str(p)) if p == "ESAP_Distractor"))
                    .then(|| binds.iter().flat_map(|b| &b.1).find_map(|a| leads.get(&g.actors.get(*a as usize)?.spawner?)))
                    .flatten();
                if let Some(at) = led {
                    *t = at.clamp(0.0, *len);
                }
                // its sections hold it till their pins are pulled: looping (Lizzy Stride asleep
                // in the pillory), or paused at their start; one with a count of its own loops
                // that many times. (`wrap`: the stretch looped over, its keys played again.)
                let mut wrap: Option<(f32, f32)> = None;
                if let Some(at) = led {
                    // (it started its loop over)
                    if *at < prev {
                        wrap = matinee.and_then(|m| g.matinees.get(m as usize)).and_then(|m| pin_sections(m).iter().map(|s| (s.0, s.0 + s.1)).find(|(s, end)| *at >= s - 1e-3 && prev <= end + 0.1));
                    }
                } else if *rate > 0.0 {
                    if let Some(m) = matinee.and_then(|m| g.matinees.get(m as usize)) {
                        let sections = pin_sections(m);
                        if loops.len() < sections.len() {
                            loops.resize(sections.len(), 0);
                        }
                        for (i, (s, l, pin, (pause, _, count))) in sections.into_iter().enumerate() {
                            if released.iter().any(|r| r.eq_ignore_ascii_case(&pin)) {
                                continue;
                            }
                            let end = s + l;
                            if pause {
                                if prev <= s && *t > s {
                                    *t = s;
                                }
                            } else if l > 0.05 && prev >= s - 1e-3 && prev < end && *t >= end && (count == 0 || loops[i] < count) {
                                loops[i] += 1;
                                wrap = Some((s, end));
                                *t = s + (*t - end).min(l);
                            }
                        }
                    }
                }
                let (lo, hi) = if *rate >= 0.0 { (prev, *t) } else { (*t, prev) };
                // (a key at a held section's very end is where it goes on from once let go, not its
                // loop's: the Prison's helper says `You're out!` there; before, it said it every loop)
                let crossed = |k: f32| match wrap {
                    Some((s, end)) => k > prev && k < end || k >= s && k <= hi,
                    None if *rate >= 0.0 => k > lo && k <= hi || (prev == 0.0 && k == 0.0),
                    None => k >= lo && k < hi,
                };
                if let Some(m) = matinee.and_then(|m| g.matinees.get(m as usize)) {
                    // event tracks fire the outputs named after their keys; sound tracks
                    // play at the group's actor
                    for (gi, gr) in m.groups.iter().enumerate() {
                        let actor = binds.iter().find(|b| b.0 == gi as u32).and_then(|b| b.1.first().copied());
                        for tr in &gr.tracks {
                            match tr {
                                dhcook::format::KTrack::Event(keys) => {
                                    for (k, name) in keys {
                                        if crossed(*k) {
                                            named_outputs.push((*op, name.clone()));
                                        }
                                    }
                                }
                                // (only the ways its track fires: forwards, backwards)
                                dhcook::format::KTrack::EventFlags(keys, [fwd, back, _]) => {
                                    if if *rate >= 0.0 { *fwd } else { *back } {
                                        for (k, name) in keys {
                                            if crossed(*k) {
                                                named_outputs.push((*op, name.clone()));
                                            }
                                        }
                                    }
                                }
                                dhcook::format::KTrack::Sound(keys) => {
                                    for (k, name) in keys {
                                        if crossed(*k) {
                                            sounds.push((name.clone(), actor));
                                        }
                                    }
                                }
                                dhcook::format::KTrack::Dialog(keys) => {
                                    for (k, event, text) in keys {
                                        if crossed(*k) {
                                            if !event.is_empty() {
                                                sounds.push((event.clone(), actor));
                                            }
                                            if !text.is_empty() {
                                                let dur = crate::audio::event_length(event).map(|l| l + 0.25).unwrap_or(1.2 + text.chars().count() as f32 / 15.0);
                                                subtitles.push((text.clone(), dur));
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                let finished = if *rate >= 0.0 { *t >= *len } else { *t <= 0.0 };
                if finished && *looping && *rate > 0.0 {
                    *t = 0.0;
                    return true;
                }
                if finished {
                    skipped |= matinee.is_none();
                    if matinee.is_none() {
                        // no cooked tracks: the event outputs (after the standard ones) at the end
                        for i in 6..g.ops[*op as usize].outputs.len() {
                            done.push((*op, i));
                        }
                    }
                    ended.push((*op, *t));
                    done.push((*op, if *rate >= 0.0 { 0 } else { 1 }));
                    interps_done = true;
                    false
                } else {
                    true
                }
            }
            Latent::Spawn { op, left, waiting, came, asked } => {
                *left -= op_dt(*op);
                if !std::mem::replace(asked, true) {
                    ask_again.extend(waiting.iter().flatten().map(|s| (*op, *s)));
                }
                if *left > 0.0 {
                    return true;
                }
                // ("Spawned" for those come, "Failed" for those refused, and "Finished" once none
                // is awaited: 0x00B90050; a save from before knows only that they were asked for)
                let all = waiting.is_none();
                let [some, refused] = std::mem::take(came);
                if some || all {
                    done.push((*op, 2));
                }
                if refused {
                    done.push((*op, 3));
                }
                if all || waiting.as_ref().is_some_and(|w| w.is_empty()) {
                    done.push((*op, 1));
                    return false;
                }
                true
            }
            Latent::After { op, out, left } => {
                *left -= op_dt(*op);
                if *left <= 0.0 {
                    done.push((*op, *out));
                    false
                } else {
                    true
                }
            }
            Latent::Dialog { actor, input, left } => {
                *left -= dt;
                if *left <= 0.0 {
                    dialogs.push((*actor, input.clone()));
                    false
                } else {
                    true
                }
            }
            Latent::DoorSwung { actor, opened, left } => {
                *left -= dt;
                if *left <= 0.0 {
                    swung.push((*actor, *opened));
                    false
                } else {
                    true
                }
            }
        });
        for (a, opened) in swung {
            self.actor_event(a, &["DisSeqEvent_Door"], OutSel::Desc(if opened { "Opened" } else { "Closed" }), None);
        }
        for (op, name) in named_outputs {
            self.fire_desc(op, &name);
        }
        for (name, actor) in sounds {
            self.effects.push(Effect::Sound(name, actor.map(Val::Actor)));
        }
        self.calls = calls;
        for (op, t) in ended {
            self.interp_pos.insert(op, t);
        }
        for (a, how) in left {
            match how {
                1 => self.effects.push(Effect::Hide(Val::Actor(a), Some(true))),
                _ => self.set_physics.push((vec![Val::Actor(a)], "PHYS_RigidBody".into())),
            }
        }
        for (text, dur) in subtitles {
            self.effects.push(Effect::Subtitle(text, dur));
        }
        for (op, s) in ask_again {
            self.ask_spawns(op, &[s]);
        }
        for (op, out) in done {
            self.fire(op, out);
        }
        if interps_done && !full_matinee() && skipped {
            self.effects.push(Effect::FadeIn(0.8));
        }
        for (actor, input) in dialogs {
            self.dialog_finished(actor, &input);
        }
    }
}

/// How long a door takes to swing (`interact::animate_doors`).
const DOOR_SWING: f32 = 0.65;

/// Which output of an event to fire.
#[derive(Clone, Copy)]
pub enum OutSel {
    Index(usize),
    Desc(&'static str),
    /// every output at once (`FireGeneratedEvents` without an output list)
    All,
}

fn initial_value(v: &dhcook::format::KVar) -> Val {
    let p = &v.props;
    let get = |k: &str| p.get(k).map(Val::from_k);
    match v.class.as_str() {
        "SeqVar_Bool" => Val::Bool(get("bValue").and_then(|x| x.as_bool()).unwrap_or(false)),
        "SeqVar_Int" => Val::Int(get("IntValue").and_then(|x| x.as_f32()).unwrap_or(0.0) as i32),
        "SeqVar_Float" => Val::Float(get("FloatValue").and_then(|x| x.as_f32()).unwrap_or(0.0)),
        "SeqVar_String" => get("StrValue").unwrap_or(Val::Str(String::new())),
        "SeqVar_ObjectList" => get("ObjList").unwrap_or(Val::List(Vec::new())),
        "DisSeqVar_Task" => get("m_pDummyTask").or_else(|| get("m_pObjective")).unwrap_or(Val::None),
        "InterpData" => get("InterpLength").unwrap_or(Val::None),
        _ => get("ObjValue").unwrap_or(Val::None),
    }
}

fn full_matinee() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("DH_FULL_MATINEE").is_ok())
}

/// Strip input glyph markup ("Press `GBA_Use` on ...").
pub fn clean_text(s: &str) -> String {
    let mut out = String::new();
    let mut parts = s.split('`');
    if let Some(first) = parts.next() {
        out.push_str(first);
    }
    for (i, p) in parts.enumerate() {
        if i % 2 == 0 {
            // the original PC bindings (DefaultInput.ini)
            use crate::bindings::{hint, Act};
            let key = match p.to_ascii_lowercase().as_str() {
                "gba_use" => hint(Act::Use),
                "gba_crouch" | "gba_sneak" => hint(Act::Crouch),
                "gba_jump" => hint(Act::Jump),
                "gba_sprint" => hint(Act::Sprint),
                "gba_block" => hint(Act::Block),
                "gba_fire" | "gba_primaryattack" | "gba_primary" => crate::bindings::left_mouse(),
                "gba_altfire" | "gba_secondaryattack" | "gba_secondary" => crate::bindings::right_mouse(),
                "gba_journal" => hint(Act::Journal),
                "gba_wheel" => crate::bindings::middle_mouse(),
                "gba_leanleft" => hint(Act::LeanLeft),
                "gba_leanright" => hint(Act::LeanRight),
                "gba_lean_gamepad" => format!("{} {}", hint(Act::LeanLeft), hint(Act::LeanRight)),
                "gba_healthelixir" => hint(Act::HealthElixir),
                "gba_manaelixir" => hint(Act::ManaElixir),
                "gba_zoom" => hint(Act::Zoom),
                "gba_moveforward" => hint(Act::Forward),
                "gba_movebackward" => hint(Act::Back),
                "gba_strafeleft" => hint(Act::Left),
                "gba_straferight" => hint(Act::Right),
                // (the console's sticks: the PC's movement keys and mouse)
                "key_leftstick" => format!("{}{}{}{}", hint(Act::Forward), hint(Act::Left), hint(Act::Back), hint(Act::Right)),
                "key_rightstick" => "[Mouse]".into(),
                _ => "[key]".into(),
            };
            out.push_str(&key);
        } else {
            out.push_str(p);
        }
    }
    out
}

// ---------------------------------------------------------------- systems

#[derive(Component)]
pub(crate) struct ObjectivesText;
#[derive(Component)]
struct FadeOverlay;
#[derive(Component)]
pub(crate) struct SubtitleText;

/// A line said with its subtitle (`DisSubtitle`): its words, how long its voice goes on, who
/// says it (the character, else where it was said; none: heard everywhere), its voice radius
/// (m), whether a main subtitle, and whether it comes before all (an audiograph's).
struct Said {
    text: String,
    left: f32,
    /// how long it is in all (`ScriptUi::say`)
    total: f32,
    by: Option<(Option<Entity>, Vec3)>,
    radius: f32,
    main: bool,
    priority: bool,
}

impl ScriptUi {
    /// A line begins; one voice to a speaker (its line before gives way).
    fn say(&mut self, mut s: Said) {
        s.total = s.left;
        let who = s.by.and_then(|b| b.0);
        self.said.retain(|o| if who.is_some() { o.by.and_then(|b| b.0) != who } else { o.by.is_some() || o.priority != s.priority });
        self.said.push(s);
    }

    /// A line broken off.
    pub fn unsay(&mut self, text: &str) {
        self.said.retain(|s| s.text != text);
    }
}

/// The subtitle field's open and close (`Subtitles.Open` / `Close`: `_alpha` in 0.25 s,
/// `Strong.easeOut`).
const SUB_FADE: f32 = 0.25;

/// How long before its end a skipped scene is taken up, and the view's going and coming about it.
pub const SKIP_END: f32 = 0.25;

/// `ScriptUi::hud_hidden`'s entry for the whole HUD (`SeqAct_ToggleHUD`).
pub const HUD_ALL: &str = "ALL";

/// Current screen fade (from, to, time, elapsed) and location banner.
#[derive(Resource, Default)]
pub struct ScriptUi {
    /// the HUD's parts the scripts hid (`DisSeqAct_ToggleHUDElement`: `DHE_Health`,
    /// `DHE_Mana`, `DHE_Equipment`, `DHE_Crosshair`, `DHE_StealthGem`...)
    pub hud_hidden: HashSet<String>,
    fade: Option<(f32, f32, f32, f32)>,
    /// its colour, and whether it goes once done
    fade_color: [f32; 3],
    fade_gone: bool,
    alpha: f32,
    /// a location to announce (`location` shows it)
    pub location: Option<(String, bool)>,
    /// the lines being said with their subtitles (`m_MainSubtitles`, `m_SecondarySubtitles`)
    said: Vec<Said>,
    /// the subtitle field (`Subtitles`): its text, and its alpha tween (from, to, elapsed)
    sub_field: (String, f32, f32, f32),
    /// time spent fully black
    black: f32,
    /// seconds since the objectives last changed
    objectives_age: f32,
}

impl ScriptUi {
    /// A save's HUD: the parts the scripts had hidden, and no fade or banner left over from the
    /// level's start-up.
    pub fn restore(&mut self, hidden: HashSet<String>) {
        *self = ScriptUi { hud_hidden: hidden, ..Default::default() };
    }
}

/// The place a map is, as the Heart's lines are labelled (`Dlg_HeartGadget`'s story-flag checks).
fn heart_place(map: &str, mission: usize) -> &'static str {
    let map = map.to_ascii_lowercase();
    match mission {
        _ if map.contains("distillery") => "DISTILLERY",
        _ if map.contains("dream") || map.contains("void") => "VOID",
        2 => "HUB",
        3 => "HIGH OVERSEER",
        4 => "BROTHEL",
        5 => "BRIDGE",
        6 => "BOYLE",
        7 => "TOWER RETURN",
        8 => "FLOODED",
        9 => "HUB ATTACK",
        10 => "LIGHTHOUSE",
        _ => "",
    }
}

#[allow(clippy::too_many_arguments)]
pub fn setup(
    mut commands: Commands,
    level: Option<Res<LevelInfo>>,
    mut campaign: ResMut<crate::gameplay::Campaign>,
    data: Res<crate::gamedata::Data>,
    script: Res<crate::campaign::CampaignScript>,
    stats: Res<PlayerStats>,
    (launch, trials): (Res<crate::challenge::ChallengeLaunch>, Res<crate::challenge::ChallengeProfile>),
) {
    let Some(level) = level else { return };
    // the campaign's scripts (the persistent level's) run alongside the map's
    let mut graph = level.scene.kismet.clone();
    let merged = script.0.as_ref().filter(|_| !level.scene.name.eq_ignore_ascii_case(crate::menu::MENU_MAP)).map(|c| crate::campaign::merge(&mut graph, c));
    // (every spawner known to the scripts' side, those the scripts never name too: what their
    // characters say goes by it)
    let named: HashSet<u32> = graph.actors.iter().filter_map(|a| a.spawner).collect();
    for (i, s) in level.scene.spawners.iter().enumerate().filter(|(i, _)| !named.contains(&(*i as u32))) {
        graph.actors.push(dhcook::format::KActor { name: s.name.clone(), class: "DishonoredSpawner".into(), spawner: Some(i as u32), position: s.position, ..Default::default() });
    }    let g = Arc::new(graph);
    let mut vm = Vm::new(g.clone(), &level.scene.volumes);
    vm.campaign = merged;
    // a trial's mode and its doll found before, asked of from the first frame (its sublevels
    // chosen, its doll placed at load)
    vm.expert = launch.expert;
    vm.doll_found = trials.dolls.contains(&level.scene.name.to_ascii_lowercase());
    // the doors left open
    for (i, a) in g.actors.iter().enumerate() {
        if let Some(cw) = a.instances.first().and_then(|&inst| level.scene.door(&a.name, inst)).and_then(|d| d.open_start).filter(|_| a.class == "DisDoor") {
            vm.door_open.insert(i as u32, cw);
        }
    }
    // streamed sublevels: only those the map change named start loaded
    let loaded = crate::campaign::initial_levels(&level.scene, &campaign, &script);
    for l in &level.scene.levels {
        vm.level_ops.push((l.name.clone(), l.streamed, l.ops.0, l.ops.1));
        if l.streamed && !loaded.contains(&l.name.to_ascii_lowercase()) {
            vm.inert.push((l.ops.0, l.ops.1, l.name.clone()));
        }
    }
    if !loaded.is_empty() {
        info!("streamed sublevels loaded: {loaded:?}");
    }
    // characters answer from their voice's dialogue tree
    for (ai, a) in g.actors.iter().enumerate() {
        let tree = a
            .spawner
            .and_then(|s| level.scene.spawners.get(s as usize))
            .and_then(|sp| sp.npc_type)
            .and_then(|t| level.scene.npc_types.get(t as usize))
            .and_then(|t| t.voices.first())
            .and_then(|v| level.scene.barks.get(*v as usize))
            .and_then(|b| vm.tree_by_path.get(&b.tree).copied());
        if let Some(t) = tree {
            vm.speaker_tree.entry(ai as u32).or_insert(t);
        }
        // (and first from the level's own for its spawner)
        let own = a.spawner.and_then(|s| level.scene.spawners.get(s as usize)?.voice).and_then(|v| level.scene.barks.get(v as usize)).and_then(|b| vm.tree_by_path.get(&b.tree).copied());
        if let Some(t) = own {
            vm.level_tree.insert(ai as u32, t);
        }
    }
    vm.recordings = Arc::new(level.scene.barks.iter().map(|b| b.own.clone()).collect());    vm.darkness = stats.chaos_level;
    vm.darkness_score = stats.chaos_score;
    if let Some((vals, st)) = campaign.script_state.take() {
        vm.restore_campaign(&vals, &st);
    }
    if campaign.travel.is_some() {
        vm.travel = campaign.travel.clone();
    }
    // the story so far (global story flags carry from map to map, as do the objectives given and
    // their tasks' states; the places their markers point to are the new map's scripts' to set)
    vm.flags = campaign.flags.clone();
    vm.scripted_locked = scripted_locks_at_start(&g);
    // (and those locked of themselves, `m_bLocked`: a key on the ring opens them, the Golden
    // Cat's VIP door the master key)
    vm.scripted_locked.extend(g.actors.iter().enumerate().filter(|(_, a)| a.lock.is_some() && a.usable.is_none() && a.class == "DishonoredUsableObject").map(|(i, _)| i as u32));
    if !vm.scripted_locked.is_empty() {
        info!("level scripts: {:?} start locked", vm.scripted_locked.iter().map(|a| g.actors[*a as usize].name.as_str()).collect::<Vec<_>>());
    }
    vm.objectives.clone_from(&campaign.objectives);
    vm.tasks.clone_from(&campaign.tasks);
    if vm.flags.is_empty() {
        // a map started directly: the game counts as started properly (`Global_RealGameStarted`:
        // the maps' debug loadouts stay off; the start loadout is the campaign's)
        vm.flags.insert(REAL_GAME_STARTED.into(), true);
        // (and the packs' own: the flags their campaigns set as `Global_RealGameStarted` goes
        // off, The Brigmore Witches' in `DLC07_SF_Global`: without it Daud's last fight ends in a
        // black screen, its ending's branch to the credits gated on it)
        for op in g.ops.iter().filter(|o| o.class == "SeqEvent_RemoteEvent" && matches!(o.props.get("EventName"), Some(KVal::Str(n)) if n == "Global_RealGameStarted")) {
            for &(to, input, _) in op.outputs.iter().flat_map(|o| o.links.iter()) {
                let Some(t) = g.ops.get(to as usize).filter(|t| t.class == "DisSeqAct_SetStoryFlag" && input == 0) else { continue };
                if let Some(KVal::Str(flag)) = t.props.get("m_StoryFlag") {
                    vm.flags.insert(flag.clone(), true);
                }
            }
        }
        // and where Corvo is (the campaign's flag for the place, by which the Heart speaks of it:
        // set as a mission is come to, the last one's cleared)
        let place = heart_place(&level.scene.name, crate::save::mission_index(&level.scene.name));
        for n in data.0.heart.nodes.iter().filter(|n| n.class == "CheckStoryFlag" && !n.flag.is_empty() && !place.is_empty()) {
            if n.label.trim().eq_ignore_ascii_case(place) {
                vm.flags.insert(n.flag.clone(), true);
            }
        }
        // (tests: story flags as a campaign would have left them, `DH_FLAGS=guid[,guid=0...]`:
        // The Brigmore Witches' store before Drapers Ward, `b2d85b21...`)
        for f in std::env::var("DH_FLAGS").unwrap_or_default().split(',').filter(|f| !f.is_empty()) {
            let (k, v) = f.split_once('=').unwrap_or((f, "1"));
            vm.flags.insert(k.to_ascii_lowercase(), v != "0");
        }
    }
    info!(
        "level scripts: {} ops, {} variables, {} actors, {} touch volumes, {} objectives",
        g.ops.len(),
        g.vars.len(),
        g.actors.len(),
        vm.touch.len(),
        g.objectives.len()
    );
    // a map change the campaign made: its scripts carry on here, before the new level's own (they are
    // the persistent level's: the engine runs its sequence ahead of the streamed ones'). Before, they
    // came after: `Changelevel_FadeIn` ended the cinematic mode the level had just begun in
    // (Coldridge's interrogation, the boats) and Corvo had his HUD in it
    if let (Some((oo, _)), Some(r)) = (merged, campaign.resume.take()) {
        vm.fire(oo + r, 0);
        vm.pump();
    }
    // the level has loaded (the campaign's own level events ran when the game started)
    let level_ops = merged.map(|m| m.0 as usize).unwrap_or(g.ops.len());
    for (i, op) in g.ops.iter().enumerate().take(level_ops) {
        match op.class.as_str() {
            "SeqEvent_LevelLoaded" => {
                vm.event(i as u32, 0, None);
                vm.st[i].fired = 0;
                vm.event(i as u32, 1, None);
            }
            "SeqEvent_LevelBeginning" | "SeqEvent_LevelStartup" => {
                vm.event(i as u32, 0, None);
            }
            _ => {}
        }
    }
    commands.insert_resource(vm);
    commands.insert_resource(ScriptUi::default());
    // UI: objectives (top right), location banner (top centre), fade overlay (a camera fade
    // darkens the view; the HUD's movies draw over it, as Scaleform renders after UE3's canvas:
    // "Six Months Later", the subtitles over black)
    commands.spawn((
        FadeOverlay,
        Node { width: percent(100), height: percent(100), position_type: PositionType::Absolute, ..default() },
        BackgroundColor(Color::NONE),
        GlobalZIndex(-2),
        DespawnOnExit(GameState::InGame),
    ));
    commands.spawn((
        ObjectivesText,
        Text::new(""),
        TextFont { font_size: bevy::text::FontSize::Px(22.0), ..default() },
        TextColor(Color::srgba(0.93, 0.86, 0.66, 0.9)),
        TextLayout::justify(Justify::Right),
        Node { position_type: PositionType::Absolute, right: px(28), top: px(24), width: px(520), ..default() },
        DespawnOnExit(GameState::InGame),
    ));
    commands.spawn((
        SubtitleText,
        Text::new(""),
        TextFont { font_size: bevy::text::FontSize::Px(28.0), ..default() },
        TextColor(Color::srgba(1.0, 1.0, 1.0, 0.0)),
        TextLayout::justify(Justify::Center),
        TextShadow::default(),
        Node { position_type: PositionType::Absolute, width: percent(70), left: percent(15), bottom: percent(14), ..default() },
        DespawnOnExit(GameState::InGame),
    ));
    // usable objects that are neither doors nor pickups get a prompt
    let mut n = 0;
    // (the world bounds of an actor's first mesh)
    let mesh_bounds = |a: &dhcook::format::KActor| -> Option<crate::interact::UsableBounds> {
        let inst = level.scene.instances.get(*a.instances.first()? as usize)?;
        let m = level.scene.meshes.get(inst.mesh as usize)?;
        let xf = Mat4::from_cols_array(&inst.transform);
        let (lo, hi) = (Vec3::from(m.min), Vec3::from(m.max));
        let corners = (0..8).map(|k| xf.transform_point3(Vec3::new(if k & 1 == 0 { lo.x } else { hi.x }, if k & 2 == 0 { lo.y } else { hi.y }, if k & 4 == 0 { lo.z } else { hi.z })));
        let (wlo, whi) = corners.fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(l, h), p| (l.min(p), h.max(p)));
        // (not a level's whole wall or floor; the big double doors, 5 m high, are the largest the
        // scripts use: before, at 4 m, their 29 ways out to other maps were only focused looking
        // down at the foot of the doorway)
        ((whi - wlo).max_element() < 6.0).then_some(crate::interact::UsableBounds(wlo, whi))
    };
    for (i, a) in g.actors.iter().enumerate() {
        let used = vm_events(&g, i as u32).any(|c| c == "DisSeqEvent_Used" || c == "SeqEvent_Used");
        // (characters carry their own prompt: `talk_prompts`)
        // (animated usable objects have their own: `usables`)
        if !used || a.pickup.is_some() || a.class == "DisDoor" || a.spawner.is_some() || crate::usables::animated(&level, a.usable) {
            continue;
        }
        // (one used with something carried: its own words, "Heretic's Brand", and what it asks)
        if let Some(t) = a.item_trigger.as_ref() {
            let label = t.text.trim().trim_start_matches("`GBA_Use`").trim();
            let mut ec = commands.spawn((
                Usable { actor: i as u32, label: if label.is_empty() { "Use".into() } else { label.to_string() }, name: t.name.clone(), trigger: None, hands_free: true, no_host: true },
                crate::interact::NeedsItem { item: t.item.clone(), quantity: t.quantity, remove: t.remove, radius: t.radius },
                Transform::from_translation(Vec3::from(a.position)),
                DespawnOnExit(GameState::InGame),
            ));
            if let Some(b) = mesh_bounds(a) {
                ec.insert(b);
            }
            n += 1;
            continue;
        }
        // (its tweak's words: "Door to Brigmore Manor", "`k Open"; else the HUD's own word for
        // it, `m_InteractionTexts[27]`, "Use")
        let plain = |t: &str| t.replace("`GBA_Use`", "").replace("`k", "").split_whitespace().collect::<Vec<_>>().join(" ");
        // (a trigger's own, `SeqEvent_Used`: `InteractText`, "Catch Emily", and `InteractDistance`)
        let own = g.ops.iter().find(|o| o.class == "SeqEvent_Used" && o.props.get("Originator") == Some(&KVal::Actor(i as u32)));
        let trigger = own.map(|o| if let Some(KVal::Float(d)) = o.props.get("InteractDistance") { *d / 100.0 } else { 1.28 });
        let (name, label) = match (&a.interact, own.and_then(|o| o.props.get("InteractText"))) {
            (Some((n, t)), _) => (n.clone(), plain(t)),
            (_, Some(KVal::Str(t))) => (String::new(), plain(t)),
            _ => (String::new(), String::new()),
        };
        let mut ec = commands.spawn((
            Usable { actor: i as u32, label: if label.is_empty() { "Use".into() } else { label }, name, trigger, hands_free: a.hands_free, no_host: a.no_host },
            Transform::from_translation(Vec3::from(a.position) + Vec3::Y * 0.2),
            DespawnOnExit(GameState::InGame),
        ));
        if let Some(b) = mesh_bounds(a) {
            ec.insert(b);
        }
        if let Some(r) = required_item(&g, &level.scene, i as u32) {
            info!("level scripts: {} wants {} carried", a.name, r.item);
            ec.insert(r);
        }
        n += 1;
    }
    if n > 0 {
        info!("{n} scripted usable objects");
    }
}

/// The scripts' own usable objects that start locked, as their scripts tell it: those the
/// scripts unlock (`DisSeqAct_Lock`'s Unlock, a story flag set: the Golden Cat's district doors,
/// Galvani's) whose use answers "Used But Locked". Their usable tweak's `m_bLocked` isn't cooked
/// for one with nothing to animate; before, they all opened at once.
fn scripted_locks_at_start(g: &Graph) -> HashSet<u32> {
    let mut out = HashSet::new();
    for (i, op) in g.ops.iter().enumerate() {
        if !matches!(op.class.as_str(), "DisSeqAct_Lock" | "DisSeqAct_Door") {
            continue;
        }
        let Some(unlock) = op.inputs.iter().position(|x| x.desc == "Unlock") else { continue };
        // (not those only unlocked as their other leaf is, `DisSeqEvent_Lock`: their keys aren't
        // cooked, and locked they would never open)
        if !g.ops.iter().any(|o| o.class != "DisSeqEvent_Lock" && o.outputs.iter().any(|x| x.links.iter().any(|l| l.0 == i as u32 && l.1 as usize == unlock))) {
            continue;
        }
        for l in op.vars.iter().filter(|l| l.desc == "Target") {
            for &v in &l.vars {
                let Some(KVal::Actor(a)) = g.vars.get(v as usize).and_then(|v| v.props.get("ObjValue")) else { continue };
                let Some(ka) = g.actors.get(*a as usize) else { continue };
                if ka.class != "DishonoredUsableObject" || ka.usable.is_some() {
                    continue;
                }
                let answers_locked = g.ops.iter().any(|e| {
                    e.class == "DisSeqEvent_Used"
                        && matches!(e.props.get("Originator"), Some(KVal::Actor(o)) if o == a)
                        && e.outputs.iter().any(|x| x.desc == "Used But Locked" && !x.links.is_empty())
                });
                if answers_locked {
                    out.insert(*a);
                }
            }
        }
    }
    out
}

/// The abstract item a scripted usable wants carried, as its scripts tell it: what they do
/// when it is used without it ("Used But Missing Abstract Item") asks after a story flag that
/// taking a pickup sets (the slaughterhouse's time clock: the Time Card's flag). Its usable tweak
/// (`m_pUsableObjTweaks`) isn't cooked for one with nothing to animate.
fn required_item(g: &Graph, scene: &dhcook::format::Scene, actor: u32) -> Option<crate::interact::RequiresItem> {
    let (ev, missing_out) = g.ops.iter().enumerate().find_map(|(i, o)| {
        let ours = o.class == "DisSeqEvent_Used" && matches!(o.props.get("Originator"), Some(KVal::Actor(a)) if *a == actor);
        let k = o.outputs.iter().position(|x| x.desc == "Used But Missing Abstract Item" && !x.links.is_empty())?;
        ours.then_some((i, k))
    })?;
    // the story flags it asks after
    let mut flags = HashSet::new();
    let mut seen = HashSet::new();
    let mut queue: VecDeque<(u32, u32)> = g.ops[ev].outputs[missing_out].links.iter().map(|l| (l.0, 0)).collect();
    while let Some((i, depth)) = queue.pop_front() {
        if depth > 6 || !seen.insert(i) {
            continue;
        }
        let Some(o) = g.ops.get(i as usize) else { continue };
        if o.class == "DisSeqCond_CheckStoryFlag" {
            if let Some(KVal::Str(f)) = o.props.get("m_StoryFlag") {
                flags.insert(f.clone());
            }
        }
        queue.extend(o.outputs.iter().flat_map(|x| x.links.iter().map(move |l| (l.0, depth + 1))));
    }
    // the pickup whose taking sets one
    for (i, o) in g.ops.iter().enumerate() {
        if o.class != "DisSeqAct_SetStoryFlag" || !matches!(o.props.get("m_StoryFlag"), Some(KVal::Str(f)) if flags.contains(f)) {
            continue;
        }
        for src in &g.ops {
            if src.class != "DisSeqEvent_PickupPickedUp" || !src.outputs.iter().any(|x| x.links.iter().any(|l| l.0 == i as u32 && l.1 == 0)) {
                continue;
            }
            let Some(KVal::Actor(a)) = src.props.get("Originator") else { continue };
            let item = g.actors.get(*a as usize).and_then(|a| a.pickup).and_then(|p| scene.pickups.get(p as usize)).map(|p| p.item.clone()).filter(|s| !s.is_empty());
            if let Some(item) = item {
                return Some(crate::interact::RequiresItem { item, missing_out });
            }
        }
    }
    None
}

/// What leads to another map (a level's exits, mostly `DishonoredUsableObject` doors): its
/// "Used" event goes on (through sub-sequences and remote events) to setting or going to the
/// player's travel destination (the HUD's `CHS_OVER_DOOR_LEVEL_TRANSITION`,
/// `crosshair_travelDoor`). By script actor.
pub fn travel_actors(g: &dhcook::format::Kismet) -> std::collections::HashSet<u32> {
    use std::collections::{HashSet, VecDeque};
    let mut out = HashSet::new();
    for op in &g.ops {
        if !matches!(op.class.as_str(), "DisSeqEvent_Used" | "SeqEvent_Used") {
            continue;
        }
        let Some(KVal::Actor(a)) = op.props.get("Originator") else { continue };
        if g.actors.get(*a as usize).is_none() {
            continue;
        }
        let mut seen: HashSet<u32> = HashSet::new();
        let mut queue: VecDeque<u32> = op.outputs.iter().flat_map(|o| o.links.iter().map(|l| l.0)).collect();
        let mut found = false;
        while let Some(i) = queue.pop_front() {
            if !seen.insert(i) || seen.len() > 400 {
                continue;
            }
            let Some(o) = g.ops.get(i as usize) else { continue };
            match o.class.as_str() {
                "DisSeqAct_GotoPlayerTravelDestination" | "DisSeqAct_SetPlayerTravelDestination" => {
                    found = true;
                    break;
                }
                // into a sub-sequence: its activated events
                "Sequence" | "PrefabSequence" | "PrefabSequenceContainer" => {
                    queue.extend(g.ops.iter().enumerate().filter(|(_, e)| e.parent == Some(i) && e.class == "SeqEvent_SequenceActivated").map(|(k, _)| k as u32));
                }
                // a remote event: its listeners; a `ChangeLvl_*` one asks the campaign scripts
                // for the map change (the Flooded District's, the Overseers', the bridge's, the
                // Hound Pits': 27 maps whose ways out the map's own scripts never name)
                "SeqAct_ActivateRemoteEvent" => {
                    if let Some(name) = o.props.get("EventName") {
                        if matches!(name, KVal::Str(n) if n.get(..10).is_some_and(|p| p.eq_ignore_ascii_case("ChangeLvl_"))) {
                            found = true;
                            break;
                        }
                        queue.extend(g.ops.iter().enumerate().filter(|(_, e)| e.class == "SeqEvent_RemoteEvent" && e.props.get("EventName") == Some(name)).map(|(k, _)| k as u32));
                    }
                }
                _ => {}
            }
            queue.extend(o.outputs.iter().flat_map(|x| x.links.iter().map(|l| l.0)));
        }
        if found {
            out.insert(*a);
        }
    }
    out
}

fn vm_events(g: &Graph, actor: u32) -> impl Iterator<Item = &str> + '_ {
    g.ops.iter().filter(move |o| o.props.get("Originator") == Some(&KVal::Actor(actor))).map(|o| o.class.as_str())
}

/// Who is in a conversation (their vision and attention's in-conversation tweaks).
fn conversing(vm: Res<Vm>, mut npcs: Query<(&mut Npc, &FromSpawner, &Transform), Without<Player>>, player: Query<&Transform, With<Player>>) {
    let now = vm.conversing();
    let held = vm.facing(true);
    // (a line told to turn to whom it is said to, `eDisConvoLookType_TurnToFace`)
    let said = vm.addressing();
    let turned = |s: u32| said.get(&s).filter(|a| a.1 == 2).and_then(|a| a.0);
    let at: HashMap<u32, Vec3> = npcs.iter().filter(|(_, f, _)| held.contains_key(&f.0) || said.values().any(|a| a.0 == Some(Some(f.0)))).map(|(_, f, t)| (f.0, t.translation)).collect();
    let ppos = player.single().ok().map(|t| t.translation);
    for (mut npc, from, _) in &mut npcs {
        let other = match turned(from.0) {
            Some(None) => ppos,
            Some(Some(o)) => at.get(&o).copied(),
            None => held.get(&from.0).copied().flatten().and_then(|o| at.get(&o).copied()),
        };
        if npc.held_talk != other {
            npc.held_talk = other;
        }
        let c = now.contains(&from.0);
        if npc.in_convo != c {
            npc.in_convo = c;
            if vm.trace {
                info!("kismet: {} {} a conversation", npc.name, if c { "in" } else { "out of" });
            }
        }
    }
}

/// Characters speaking near the player look at him.
#[derive(Component)]
struct TalkLook;

fn speakers_look(
    mut commands: Commands,
    vm: Res<Vm>,
    player: Query<&Transform, With<Player>>,
    npcs: Query<(Entity, &Npc, &FromSpawner, &Transform, Option<&TalkLook>, Option<&crate::npc::SceneLook>), Without<Player>>,
) {
    let Ok(pt) = player.single() else { return };
    let speaking: HashSet<u32> = vm.speakers().filter_map(|a| vm.g.actors.get(a as usize).and_then(|ka| ka.spawner)).collect();
    // (those speaking with each other face each other, their talk not Corvo's; before, two guards
    // chatting looked at him wherever he hid within 6 m)
    let facing = vm.facing(false);
    // (and each line's own word for whom it is said to and how: `m_SpokenTo`, `m_LookType`)
    let said = vm.addressing();
    let at: HashMap<u32, Vec3> = npcs.iter().filter(|(_, n, f, ..)| (facing.contains_key(&f.0) || said.values().any(|a| a.0 == Some(Some(f.0)))) && !n.is_down()).map(|(_, _, f, t, ..)| (f.0, t.translation)).collect();
    for (e, npc, from, t, talk, look) in &npcs {
        let other = facing.get(&from.0).copied().flatten();
        let mine = said.get(&from.0).copied();
        use crate::npc::SceneLook;
        let near = |p: &Vec3| p.distance(t.translation) < 12.0;
        let corvo = || SceneLook::on(SceneLook::CORVO, pt.translation);
        let whom = |o: u32| at.get(&o).copied().filter(near).map(|p| SceneLook::on(o, p));
        let target = match mine {
            Some((_, 5)) => None,
            Some((Some(None), _)) => Some(corvo()).filter(|_| near(&pt.translation)),
            Some((Some(Some(o)), _)) => whom(o),
            _ => match other {
                Some(o) => whom(o),
                None => (speaking.contains(&from.0) && t.translation.distance(pt.translation) < 6.0).then(corvo),
            },
        };
        let target = target.filter(|_| !npc.is_down());
        // (`eDisConvoLookType`: the head, the eyes, else head and torso)
        let part = match mine {
            Some((_, 3)) => 1,
            Some((_, 4)) => 2,
            _ => 0,
        };
        match (target, talk.is_some()) {
            (Some(target), _) if look.is_none() || talk.is_some() => {
                commands.entity(e).try_insert((TalkLook, SceneLook { part, ..target }));
            }
            (None, true) => {
                commands.entity(e).try_remove::<(TalkLook, crate::npc::SceneLook)>();
            }
            _ => {}
        }
    }
}

/// Characters the scripts let the player use (talk to, give orders) get a prompt naming them.
fn talk_prompts(
    mut commands: Commands,
    time: Res<Time>,
    mut next: Local<f32>,
    vm: Res<Vm>,
    data: Res<crate::gamedata::Data>,
    npcs: Query<(Entity, &Npc, &FromSpawner, Option<&Usable>)>,
) {
    *next -= time.delta_secs();
    if *next > 0.0 {
        return;
    }
    *next = 0.4;
    for (e, npc, from, usable) in &npcs {
        let actor = vm.g.actors.iter().position(|a| a.spawner == Some(from.0)).map(|a| a as u32);
        // (whatever side it is on, out of a fight: Rothwild, of the butchers against Daud, is
        // questioned where he stands, his scripts asking whether he has seen Daud first; before,
        // only those not against him answered)
        let can = actor.filter(|&a| (vm.usable(a) || vm.talkable(a)) && !npc.is_down() && npc.alert != crate::npc::Alert::Combat);
        match (can, usable) {
            (Some(a), None) => {
                let (package, object) = npc.pawn.split_once('.').unwrap_or((&npc.pawn, &npc.pawn));
                // (the HUD's "Talk", `m_InteractionTexts[29]`, under their name)
                let name = data.0.pawn_names.get(object).or(data.0.pawn_names.get(package)).cloned().unwrap_or_default();
                commands.entity(e).try_insert(Usable { actor: a, label: "Talk".into(), name, trigger: None, hands_free: true, no_host: true });
            }
            (None, Some(_)) => {
                commands.entity(e).try_remove::<Usable>();
            }
            _ => {}
        }
    }
}

/// Granny Rags' wedding (`DisDLC07TriggerGrannyRecipe`, `DisDLC07SeqEvent_GrannyRecipe`): a body
/// that may stand for the groom, and one for the bride, laid in her circle; found, lost, changed
/// for another, both there, one gone.
fn recipe_events(
    mut vm: ResMut<Vm>,
    level: Option<Res<crate::level::LevelInfo>>,
    npcs: Query<(Entity, &Npc, &FromSpawner, &Transform)>,
    mut st: Local<HashMap<u32, (Option<Entity>, Option<Entity>)>>,
) {
    let Some(level) = level else { return };
    let circles: Vec<(u32, Vec3, (f32, f32, Vec<String>, Vec<String>))> =
        vm.g.actors.iter().enumerate().filter_map(|(i, a)| a.recipe.clone().map(|r| (i as u32, Vec3::from(a.position), r))).collect();
    for (actor, at, (r, h, grooms, brides)) in circles {
        let fits = |n: &Npc, from: &FromSpawner, names: &[String]| -> bool {
            let tail = n.pawn.rsplit('.').next().unwrap_or(&n.pawn);
            let lineage = level.scene.spawners.get(from.0 as usize).and_then(|s| s.npc_type).and_then(|t| level.scene.npc_types.get(t as usize)).map(|t| t.lineage.as_slice()).unwrap_or(&[]);
            names.iter().any(|w| w.eq_ignore_ascii_case(tail) || lineage.iter().any(|l| l.eq_ignore_ascii_case(w)))
        };
        let inside: Vec<(Entity, &Npc, &FromSpawner)> = npcs
            .iter()
            .filter(|(_, n, _, t)| n.is_down() && (t.translation - at).with_y(0.0).length() <= r && (t.translation.y - at.y).abs() <= h + 0.6)
            .map(|(e, n, f, _)| (e, n, f))
            .collect();
        let pick = |names: &[String], now: Option<Entity>| -> Option<Entity> {
            let ok: Vec<Entity> = inside.iter().filter(|(_, n, f)| fits(n, f, names)).map(|x| x.0).collect();
            now.filter(|e| ok.contains(e)).or_else(|| ok.first().copied())
        };
        let (g0, b0) = st.get(&actor).copied().unwrap_or((None, None));
        let (g1, b1) = (pick(&grooms, g0), pick(&brides, b0));
        if (g0, b0) == (g1, b1) {
            continue;
        }
        st.insert(actor, (g1, b1));
        let mut outs: Vec<&str> = Vec::new();
        for (was, now, who) in [(g0, g1, "Groom"), (b0, b1, "Bride")] {
            match (was, now) {
                (None, Some(_)) => outs.push(if who == "Groom" { "Groom Found" } else { "Bride Found" }),
                (Some(_), None) => outs.push(if who == "Groom" { "Groom Lost" } else { "Bride Lost" }),
                (Some(a), Some(b)) if a != b => outs.push(if who == "Groom" { "Groom Has Changed" } else { "Bride Has Changed" }),
                _ => {}
            }
        }
        let (both0, both1) = (g0.is_some() && b0.is_some(), g1.is_some() && b1.is_some());
        if both1 && !both0 {
            outs.push("Both Are Now Present");
        } else if both0 && !both1 {
            outs.push("One Or More Are No Longer Present");
        }
        for o in outs {
            vm.actor_event(actor, &["DisDLC07SeqEvent_GrannyRecipe"], OutSel::Desc(o), Some(Val::Player));
        }
    }
}

/// The scripts' jolts to the view (`DisSeqAct_CameraShake`), as a blow's: the strongest held
/// to what the view's spring takes (the Slaughterhouse's debug shake asks a billion).
fn script_shakes(mut vm: ResMut<Vm>, mut shake: MessageWriter<crate::player::ShakeCamera>) {
    for f in std::mem::take(&mut vm.shakes) {
        shake.write(crate::player::ShakeCamera(f.clamp(0.0, 1500.0)));
    }
}

/// A gun or a bow fired (`DisDLC07SeqEvent_PlayerFiredWeapon`: Corvo shot at in Daud's dream).
fn fired_events(mut vm: ResMut<Vm>, powers: Option<Res<crate::powers::Powers>>, mut last: Local<u32>, player: Query<&crate::player::Player>, mut was_grounded: Local<Option<bool>>) {
    use crate::powers::Power;
    // (back on the ground after a jump or a fall: `DisDLC06SeqEvent_Landed`)
    if let Ok(p) = player.single() {
        if *was_grounded == Some(false) && p.grounded {
            for ev in class_ops(&vm.g, "DisDLC06SeqEvent_Landed") {
                vm.event(ev, 0, Some(Val::Player));
            }
        }
        *was_grounded = Some(p.grounded);
    }
    let Some(powers) = powers else { return };
    if powers.cast_seq == *last {
        return;
    }
    *last = powers.cast_seq;
    if matches!(powers.cast_power, Power::Pistol | Power::ExplosiveBullet | Power::Crossbow | Power::SleepDart | Power::IncendiaryBolt | Power::ExplosiveBolt) {
        for ev in class_ops(&vm.g, "DisDLC07SeqEvent_PlayerFiredWeapon") {
            vm.event(ev, 0, Some(Val::Player));
        }
    }
}

/// Things destroyed (`SeqEvent_Destroyed`): river krusts killed (the Hound Pits' story
/// flags for clearing the shore).
fn destroyed_events(mut vm: ResMut<Vm>, krusts: Option<Res<crate::krust::KrustLog>>) {
    let Some(krusts) = krusts else { return };
    if !krusts.is_changed() {
        return;
    }
    let dead: Vec<u32> = vm.g.actors.iter().enumerate().filter(|(_, a)| a.krust.is_some_and(|k| krusts.dead.contains_key(&k))).map(|(i, _)| i as u32).collect();
    for a in dead {
        if vm.destroyed.insert(a) {
            vm.actor_event(a, &["SeqEvent_Destroyed"], OutSel::Index(0), Some(Val::Player));
        }
    }
    // (and their pearls taken: `DisSeqEvent_RiverKrustLooted`, The Brigmore Witches' pearls
    // for the manor's gate)
    let looted: Vec<u32> = vm.g.actors.iter().enumerate().filter(|(_, a)| a.krust.is_some_and(|k| krusts.dead.get(&k) == Some(&true))).map(|(i, _)| i as u32).collect();
    for a in looted {
        if vm.looted.insert(a) {
            vm.actor_event(a, &["DisSeqEvent_RiverKrustLooted"], OutSel::Index(0), Some(Val::Player));
        }
    }
}

/// Turn world happenings into script events.
#[allow(clippy::too_many_arguments)]
fn world_events(
    mut vm: ResMut<Vm>,
    mut used: MessageReader<Interaction>,
    (mut spawned, mut outcomes): (MessageReader<NpcSpawned>, MessageReader<crate::npc::SpawnOutcome>),
    (mut power_used, mut power_equipped, possession, mut hits): (MessageReader<crate::powers::PowerUsed>, MessageReader<crate::powers::PowerEquipped>, Res<crate::possession::Possession>, MessageReader<crate::gameplay::NpcHit>),
    player: Query<(&Transform, &Player)>,
    npcs: Query<(Entity, &Npc, &FromSpawner, &Transform), Without<Player>>,
    (cam, rapier): (Query<&GlobalTransform, With<crate::player::PlayerCamera>>, bevy_rapier3d::prelude::ReadRapierContext),
    (journal, stats, bites, hosts, level, powers): (Res<crate::journal::Journal>, Res<crate::gameplay::PlayerStats>, Res<crate::swarm::RatBites>, Query<&crate::possession::Host, Without<Npc>>, Option<Res<crate::level::LevelInfo>>, Option<Res<crate::powers::Powers>>),
    assassin_marks: Query<(Has<crate::npc::AssassinClip>, Has<crate::npc::DropKilled>)>,
) {
    let vm = &mut *vm;
    // what Corvo holds, by the original's classes (`DisConv_HasInventoryItemEquipped`): the
    // sword drawn, and the left hand's weapon
    {
        use crate::powers::Power;
        vm.equipped.clear();
        if !stats.sheathed && !stats.unarmed {
            vm.equipped.push("DishonoredWepSword".into());
        }
        let left = match powers.as_ref().map(|p| p.selected) {
            Some(Power::Pistol | Power::ExplosiveBullet) => Some("DishonoredWepPistol"),
            Some(Power::Crossbow | Power::SleepDart | Power::IncendiaryBolt | Power::ExplosiveBolt) => Some("DishonoredWepCrossbow"),
            Some(Power::Grenade | Power::StickyGrenade) => Some("DishonoredWepGrenade"),
            Some(Power::SpringRazor) => Some("DishonoredWepSpringRazor"),
            _ => None,
        };
        vm.equipped.extend(left.map(String::from));
        // (and what he has, `DisConv_HasInventoryItem`: his weapons by class, his gear by item)
        vm.owned.clear();
        if !stats.unarmed {
            vm.owned.push("DishonoredWepSword".into());
        }
        if stats.weapons && !stats.no_pistol {
            vm.owned.push("DishonoredWepPistol".into());
        }
        if stats.weapons && !stats.no_crossbow {
            vm.owned.push("DishonoredWepCrossbow".into());
        }
        vm.owned.extend(stats.items.iter().filter(|(_, n)| **n > 0).map(|(k, _)| k.clone()));
    }
    vm.in_combat = npcs.iter().any(|(_, n, _, _)| !n.is_down() && n.hostile() && n.mode == Mode::Combat);
    vm.readings.0 = stats.health;
    vm.readings.1 = stats.mana;
    vm.readings.2.clear();
    vm.readings.2.extend(npcs.iter().map(|(_, n, s, _)| (s.0, n.health)));
    // Corvo going into a rat and out (`DisSeqEvent_RatPossess`: the Lighthouse's sewers)
    let rat = possession.host.and_then(|h| hosts.get(h).ok()).is_some_and(|h| !h.fish && !h.rooted);
    if rat != vm.in_rat {
        vm.in_rat = rat;
        for ev in class_ops(&vm.g, "DisSeqEvent_RatPossess") {
            vm.event(ev, if rat { 0 } else { 1 }, Some(Val::Player));
        }
    }
    // rats biting Corvo (`DisSeqEvent_AttackedByRats`)
    if bites.0 != vm.rat_bites {
        vm.rat_bites = bites.0;
        for ev in class_ops(&vm.g, "DisSeqEvent_AttackedByRats") {
            vm.event(ev, 0, Some(Val::Player));
        }
    }
    // the journal closed after being looked at (`DisSeqEvent_JournalViewed`: the dream goes
    // on once the powers page has been seen)
    if journal.viewed != vm.journal_viewed {
        vm.journal_viewed = journal.viewed;
        for ev in class_ops(&vm.g, "DisSeqEvent_JournalViewed") {
            vm.event(ev, 0, Some(Val::Player));
        }
    }
    // an objective coming up (`DisSeqEvent_TaskActivated` `m_pObjective`: the Bridge's markers)
    let active_count = vm.objectives.len() + vm.tasks.values().filter(|s| s.0 == TaskState::Active).count();
    let task_evs = if active_count != vm.active_count {
        vm.active_count = active_count;
        class_ops(&vm.g, "DisSeqEvent_TaskActivated")
    } else {
        Vec::new()
    };
    for ev in task_evs {
        let Some(t) = vm.ps(ev, "m_pObjective") else { continue };
        let active = vm.objectives.contains(&t) || vm.tasks.get(&t).is_some_and(|s| s.0 == TaskState::Active);
        if active && vm.task_events.insert(ev) {
            vm.event(ev, 0, Some(Val::Player));
        }
    }
    // Corvo's mana crossing a threshold (`DisSeqEvent_PlayerManaThreshold`: above, below)
    if let Some(was) = vm.mana_was.replace(stats.mana).filter(|w| *w != stats.mana) {
        for ev in class_ops(&vm.g, "DisSeqEvent_PlayerManaThreshold") {
            let t = vm.pi(ev, "m_ManaThreshold").unwrap_or(0) as f32;
            if was < t && stats.mana >= t {
                vm.event(ev, 0, Some(Val::Player));
            } else if was >= t && stats.mana < t {
                vm.event(ev, 1, Some(Val::Player));
            }
        }
    }
    // the character Corvo is in: its spawner's possession events start and finish
    vm.possessed = possession.host.and_then(|h| npcs.get(h).ok()).map(|(_, _, f, _)| f.0);
    if vm.possessed != vm.possessed_was {
        if let Some(a) = vm.possessed_was.and_then(|s| vm.spawner_actor.get(&s).copied()) {
            vm.actor_event(a, &["DisSeqEvent_Possessed"], OutSel::Desc("Finished"), Some(Val::Player));
        }
        if let Some(a) = vm.possessed.and_then(|s| vm.spawner_actor.get(&s).copied()) {
            vm.actor_event(a, &["DisSeqEvent_Possessed"], OutSel::Desc("Started"), Some(Val::Player));
        }
        vm.possessed_was = vm.possessed;
    }
    // where everyone is (`SeqAct_GetDistance`), and who they are
    vm.npc_pos.clear();
    vm.npc_health.clear();
    vm.npc_duty.clear();
    for (_, n, f, t) in &npcs {
        vm.npc_health.insert(f.0, if n.mode == Mode::Dead { 0.0 } else { n.health.max(1e-3) });
        if !n.is_down() {
            vm.npc_pos.insert(f.0, t.translation);
            vm.npc_duty.insert(f.0, (!n.patrol.on).then_some(n.home));
        }
        if !vm.npc_pawn.contains_key(&f.0) {
            vm.npc_pawn.insert(f.0, n.pawn.clone());
        }
    }
    // Corvo inside a creature is the possession proxy (its own triggers)
    vm.player_proxy = possession.body.is_some();
    vm.blinking = powers.as_ref().is_some_and(|p| p.blink.is_some());
    // patrollers reaching their nav points
    if vm.patrol_points.is_none() {
        let pts: Vec<(u32, Vec3)> = vm
            .events_of
            .iter()
            .filter(|(_, evs)| evs.iter().any(|&e| vm.g.ops[e as usize].class == "DisSeqEvent_PatrolPointReached"))
            .filter_map(|(a, _)| vm.g.actors.get(*a as usize).map(|ka| (*a, Vec3::from(ka.position))))
            .collect();
        vm.patrol_points = Some(pts);
    }
    if let Some(pts) = vm.patrol_points.clone().filter(|p| !p.is_empty()) {
        let mut now = HashSet::new();
        for (a, at) in &pts {
            for (s, p) in &vm.npc_pos {
                if (p.xz() - at.xz()).length() < 1.2 && (p.y - at.y).abs() < 2.5 {
                    now.insert((*a, *s));
                }
            }
        }
        let arrived: Vec<(u32, u32)> = now.difference(&vm.at_points).copied().collect();
        vm.at_points = now;
        for (a, s) in arrived {
            let who = vm.spawner_actor.get(&s).map(|x| Val::Actor(*x));
            // "From Patrol Behavior" on its rounds, "From Guard Behavior" for one keeping its post
            // there (the scripts' guard order); older points have only "Out", which a guard's
            // arrival can't reach. One passing by on other business: only those older points
            let at = pts.iter().find(|(p, _)| *p == a).map(|(_, at)| *at).unwrap_or_default();
            let out = match vm.npc_duty.get(&s).copied().flatten() {
                None => Some(0),
                Some(home) if (home.xz() - at.xz()).length() < 1.2 => Some(1),
                Some(_) => None,
            };
            for ev in vm.events_of.get(&a).cloned().unwrap_or_default() {
                let op = &vm.g.ops[ev as usize];
                if op.class != "DisSeqEvent_PatrolPointReached" {
                    continue;
                }
                let older = op.outputs.len() == 1;
                if let Some(o) = out.or(older.then_some(0)).filter(|o| *o < op.outputs.len()) {
                    vm.event(ev, o, who.clone());
                }
            }
        }
    }
    // what Corvo looks at (`SeqEvent_LOS`: within its distance and so many pixels of the
    // screen's centre, on a 1280-wide view)
    if let Ok(c) = cam.single() {
        let (eye, fwd) = (c.translation(), c.forward().as_vec3());
        vm.player_view = Some((eye, fwd));
        let ctx = rapier.single().ok();
        let walls = bevy_rapier3d::prelude::QueryFilter::default().groups(bevy_rapier3d::prelude::CollisionGroups::new(bevy_rapier3d::prelude::Group::ALL, crate::level::GROUP_SIGHT));
        let g = vm.g.clone();
        for (ev, op) in g.ops.iter().enumerate().filter(|(_, o)| o.class == "SeqEvent_LOS") {
            let ev = ev as u32;
            let Some(KVal::Actor(a)) = op.props.get("Originator") else { continue };
            let Some(ka) = g.actors.get(*a as usize) else { continue };
            // (one attached to a character: where it is now, as far from it as when attached)
            let carried = vm.touch_follow.get(a).and_then(|(s, o)| Some(Vec3::from(ka.position) + vm.npc_pos.get(s)? - (*o)?));
            let at = carried.or_else(|| ka.spawner.and_then(|s| vm.npc_pos.get(&s).copied())).or_else(|| vm.moved.get(a).copied()).unwrap_or(Vec3::from(ka.position));
            let to = at - eye;
            let d = to.length();
            let range = vm.pf(ev, "TriggerDistance").unwrap_or(0.0) * 0.01;
            let px = vm.pf(ev, "ScreenCenterDistance").unwrap_or(50.0);
            let cosang = to.normalize_or_zero().dot(fwd);
            let tan = (1.0 - cosang * cosang).max(0.0).sqrt() / cosang.max(1e-3);
            let mut seen = cosang > 0.0 && tan * 640.0 <= px && (range <= 0.0 || d <= range);
            if seen && vm.pb(ev, "bCheckForObstructions").unwrap_or(true) {
                if let Some(ctx) = &ctx {
                    seen = d < 0.5 || ctx.cast_ray(eye, to / d, d - 0.3, true, walls).is_none();
                }
            }
            let was = vm.looking.contains(&ev);
            if seen && !was {
                vm.looking.insert(ev);
                vm.event(ev, 0, Some(Val::Player));
            } else if !seen && was {
                vm.looking.remove(&ev);
                vm.event(ev, 1, Some(Val::Player));
            }
        }
    }
    // where the player and the speaking characters are (for the dialogue hooks), and what
    // those in conversations are doing (characters answering for one-shot dialogue actors too);
    // what Corvo possesses, as one setting hooks off (a rat, a character's own group)
    vm.player_pos = player.single().ok().map(|(t, _)| t.translation);
    vm.player_group = possession.host.and_then(|h| match npcs.get(h) {
        Ok((_, n, _, _)) => Some(n.story_group.rsplit('.').next().unwrap_or("").to_string()),
        Err(_) => hosts.get(h).ok().map(|ho| if !ho.fish && !ho.rooted { "Twk_ID_Rats".to_string() } else { String::new() }),
    });
    let mut speaking: Vec<u32> = vm.speaker_tree.keys().chain(vm.level_tree.keys()).chain(vm.pawn_oneshot.keys()).copied().collect();
    speaking.extend(vm.g.dialogs.iter().flat_map(|d| d.me.iter().chain(d.others.iter().flatten())).copied());
    speaking.extend(vm.convs.iter().map(|c| c.0));
    speaking.extend(vm.conv_look.as_ref().and_then(|l| l.speaker));
    speaking.sort_unstable();
    speaking.dedup();
    for a in speaking {
        let Some(s) = vm.g.actors.get(a as usize).and_then(|ka| ka.spawner) else { continue };
        if let Some((ne, n, _, t)) = npcs.iter().find(|(_, n, f, _)| f.0 == s && !n.is_down()) {
            vm.speaker_pos.insert(a, t.translation);
            vm.speaker_group.insert(a, n.story_group.rsplit('.').next().unwrap_or("").to_string());
            vm.speaker_voices.insert(a, [n.level_voice, n.voice]);
            if !vm.speaker_tweaks.contains_key(&a) {
                // (its tweak and those it derives from, then its pawn's archetype)
                let mut tw = n.npc_type.and_then(|i| level.as_ref()?.scene.npc_types.get(i as usize)).map(|ty| ty.lineage.clone()).unwrap_or_default();
                tw.push(n.pawn.rsplit('.').next().unwrap_or("").to_string());
                vm.speaker_tweaks.insert(a, tw);
            }
            if possession.host == Some(ne) {
                vm.speaker_possessed.insert(a);
            } else {
                vm.speaker_possessed.remove(&a);
            }
            if n.suspecting {
                vm.speaker_suspecting.insert(a);
            } else {
                vm.speaker_suspecting.remove(&a);
            }
            // (`eDisConvCombatStatus` by its behaviour, as roshan's r614/blink research read it:
            // fighting, noticing, panicking, else)
            vm.speaker_status.insert(
                a,
                match n.mode {
                    _ if n.is_down() => 0,
                    Mode::Combat | Mode::Choked => 0,
                    Mode::Investigate | Mode::Search => 1,
                    Mode::Flee => 2,
                    _ => 3,
                },
            );
            vm.speaker_faction.insert(a, n.faction.rsplit('.').next().unwrap_or("").to_string());
            vm.speaker_relation.insert(a, crate::npc::relation_to_corvo(&n, level.as_deref()));
            let busy = match n.mode {
                Mode::Combat | Mode::Flee | Mode::Choked => Some(Busy::Fighting),
                Mode::Investigate | Mode::Search => Some(Busy::Noticing),
                _ => None,
            };
            match busy {
                Some(b) => vm.speaker_busy.insert(a, b),
                None => vm.speaker_busy.remove(&a),
            };
        } else {
            vm.speaker_pos.remove(&a);
            // (its character gone: down, or not yet come)
            if npcs.iter().any(|(_, n, f, _)| f.0 == s && n.is_down()) {
                vm.speaker_status.insert(a, 0);
                vm.speaker_busy.insert(a, Busy::Down);
            } else {
                vm.speaker_busy.remove(&a);
            }
        }
    }
    if vm.sight_slots.is_none() {
        let g = vm.g.clone();
        let slots = g.dialog_trees.iter().enumerate().flat_map(|(t, tree)| tree.conversations.iter().flat_map(move |c| c.barred.iter().filter(|b| b.1 & 8 != 0).map(move |b| (t, b.0))));
        let mut slots: Vec<(usize, i32)> = slots.collect();
        slots.sort_unstable();
        slots.dedup();
        vm.sight_slots = Some(slots);
    }
    let pairs = vm.sight_pairs();
    if !pairs.is_empty() {
        let ctx = rapier.single().ok();
        let walls = bevy_rapier3d::prelude::QueryFilter::default().groups(bevy_rapier3d::prelude::CollisionGroups::new(bevy_rapier3d::prelude::Group::ALL, crate::level::GROUP_SIGHT));
        let apart = pairs.into_iter().filter(|(me, who)| {
            let (Some(a), Some(b), Some(ctx)) = (vm.speaker_pos.get(me), vm.speaker_pos.get(who), &ctx) else { return false };
            let (a, to) = (*a + Vec3::Y * 0.7, *b - *a);
            let d = to.length();
            d > 0.5 && ctx.cast_ray(a, to / d, d - 0.3, true, walls).is_some()
        });
        let apart: HashSet<(u32, u32)> = apart.collect();
        if apart != vm.speakers_apart {
            if vm.trace {
                info!("kismet: speakers out of each other's sight: {apart:?}");
            }
            vm.speakers_apart = apart;
        }
    }
    let quiets = |c: &&(u32, usize, usize, usize, f32)| vm.g.dialog_trees.get(c.1).and_then(|t| t.conversations.get(c.2)).is_some_and(|cv| cv.quiets);
    let talkers: HashSet<u32> = vm.convs.iter().filter(quiets).flat_map(|c| (0..12).filter(|s| *s != 2).filter_map(|s| vm.slot_speaker(c.0, s))).filter_map(|a| vm.g.actors.get(a as usize)?.spawner).collect();
    vm.quieting = if talkers.is_empty() { HashSet::new() } else { npcs.iter().filter(|(_, _, f, _)| talkers.contains(&f.0)).map(|n| n.0).collect() };
    // the speaker the player's view is held on: its head (`DHR_HEAD`), where it is now
    if let Some(head) = vm.conv_look.as_ref().and_then(|l| l.speaker).and_then(|a| vm.speaker_at(a).first().copied()).map(|p| p + Vec3::Y * 0.75) {
        if let Some(l) = vm.conv_look.as_mut() {
            l.at = Some(head);
        }
    }
    // touch volumes (those attached to a character move with it, those the scripts moved are
    // where they were moved)
    let mut moved: HashMap<u32, Vec3> = vm.moved.iter().filter_map(|(a, p)| Some((*a, *p - Vec3::from(vm.g.actors.get(*a as usize)?.position)))).collect();
    for (a, (spawner, origin)) in vm.touch_follow.iter_mut() {
        if let Some((_, _, _, t)) = npcs.iter().find(|(_, n, f, _)| f.0 == *spawner && !n.is_down()) {
            let o = *origin.get_or_insert(t.translation);
            moved.insert(*a, t.translation - o);
        }
    }
    if let Ok((pt, p)) = player.single() {
        let probe = pt.translation;
        // (Corvo's whole capsule touches, as UE3's collision cylinder does: a flat trigger on
        // the floor is walked through below his middle)
        use bevy_rapier3d::parry;
        let capsule = parry::shape::Capsule::new_y(p.body().half(), p.body().radius());
        let mut inside = HashSet::new();
        for (actor, hulls) in &vm.touch {
            if !vm.collides(*actor, vm.starts_off.contains(actor)) {
                continue;
            }
            let at = probe - moved.get(actor).copied().unwrap_or(Vec3::ZERO);
            let pose = parry::math::Pose::translation(at.x, at.y, at.z);
            if hulls.iter().any(|h| parry::query::intersection_test(&parry::math::Pose::IDENTITY, h.raw.as_ref(), &pose, &capsule).unwrap_or_else(|_| h.contains_point(Vec3::ZERO, Quat::IDENTITY, at))) {
                inside.insert(*actor);
            }
        }
        // (a Blink under way: the volumes whose events ignore it (`m_bIgnoreBlink`) stay as they
        // were until it ends, our reading, so that one flown past isn't touched and one landed in is)
        if vm.blinking {
            let held: Vec<u32> = inside.symmetric_difference(&vm.touching).copied().filter(|a| vm.ignores_blink(*a)).collect();
            for a in held {
                if !inside.remove(&a) {
                    inside.insert(a);
                }
            }
        }
        let entered: Vec<u32> = inside.difference(&vm.touching).copied().collect();
        let left: Vec<u32> = vm.touching.difference(&inside).copied().collect();
        vm.touching = inside;
        let who = Toucher::Player { proxy: vm.player_proxy };
        for a in entered {
            vm.touch_event(a, 0, who, Val::Player);
        }
        for a in left {
            vm.touch_event(a, 1, who, Val::Player);
        }
    // characters walking into and out of the volumes whose events they can set off
    if vm.npc_touch_actors.is_none() {
        let g = vm.g.clone();
        let list: Vec<u32> = vm
            .touch
            .iter()
            .map(|(a, _)| *a)
            .filter(|a| {
                vm.events_of.get(a).is_some_and(|evs| {
                    evs.iter().any(|&ev| matches!(g.ops[ev as usize].class.as_str(), "SeqEvent_Touch" | "DisSeqEvent_Touch") && matches!(g.ops[ev as usize].props.get("bPlayerOnly"), Some(KVal::Bool(false))))
                })
            })
            .collect();
        vm.npc_touch_actors = Some(list);
    }
    let watched = vm.npc_touch_actors.clone().unwrap_or_default();
    if !watched.is_empty() {
        let mut now: HashSet<(u32, u32)> = HashSet::new();
        // (bodies too: the events that let them, `bAllowDeadPawns`, answer them)
        vm.down_spawners = npcs.iter().filter(|(_, n, _, _)| n.is_down()).map(|(_, _, f, _)| f.0).collect();
        for (_, _n, f, t) in &npcs {
            for &a in &watched {
                let Some(hulls) = vm.touch.iter().find(|(x, _)| *x == a).map(|(_, h)| h).filter(|_| vm.collides(a, vm.starts_off.contains(&a))) else { continue };
                let at = t.translation - moved.get(&a).copied().unwrap_or(Vec3::ZERO);
                if hulls.iter().any(|h| h.contains_point(Vec3::ZERO, Quat::IDENTITY, at)) {
                    now.insert((a, f.0));
                }
            }
        }
        let entered: Vec<(u32, u32)> = now.difference(&vm.npc_touching).copied().collect();
        let left: Vec<(u32, u32)> = vm.npc_touching.difference(&now).copied().collect();
        vm.npc_touching = now;
        for (a, s) in entered {
            if vm.trace {
                info!("kismet: character of spawner {s} ({}) touches {}", vm.npc_pawn.get(&s).map(|x| x.as_str()).unwrap_or("?"), vm.g.actors.get(a as usize).map(|x| x.name.as_str()).unwrap_or("?"));
            }
            if let Some(&sa) = vm.spawner_actor.get(&s) {
                let down = vm.down_spawners.contains(&s);
                vm.touch_event(a, 0, Toucher::Npc { spawner: s, down }, Val::Actor(sa));
            }
        }
        for (a, s) in left {
            if let Some(&sa) = vm.spawner_actor.get(&s) {
                let down = vm.down_spawners.contains(&s);
                vm.touch_event(a, 1, Toucher::Npc { spawner: s, down }, Val::Actor(sa));
            }
        }
    }
        if p.crouched != vm.player_crouch {
            vm.player_crouch = p.crouched;
            for ev in class_ops(&vm.g, "DisSeqEvent_PlayerCrouch") {
                let i = if p.crouched { 2 } else { 0 };
                vm.event(ev, i, None);
            }
        }
    }
    // powers: the Outsider's tutorial waits for Blink to be equipped and used
    // (the output of the power used, at its level: "Blink 1", "Windblast 2"; before, every
    // power set off "DarkVision 1")
    for used in power_used.read() {
        let Some(key) = used.0.key() else { continue };
        for ev in class_ops(&vm.g, "DisSeqEvent_PowerUsed") {
            if let Some(i) = power_used_output(&vm.g.ops[ev as usize], key, stats.power(key)) {
                vm.event(ev, i, Some(Val::Player));
            }
        }
    }
    // (so too the power put in hand: the dream's "equip Blink" line goes once Blink is)
    for eq in power_equipped.read() {
        let Some(key) = eq.0.key() else { continue };
        for ev in class_ops(&vm.g, "DisSeqEvent_PowerEquipped") {
            if let Some(i) = power_used_output(&vm.g.ops[ev as usize], key, stats.power(key)) {
                vm.event(ev, i, Some(Val::Player));
            }
        }
    }
    // something planted on a character (`DisDLC06SeqEvent_NPCPutPocketed`: Timsh's document)
    for a in std::mem::take(&mut vm.put_pocketed) {
        vm.actor_event(a, &["DisDLC06SeqEvent_NPCPutPocketed"], OutSel::Index(0), Some(Val::Player));
    }
    // Pull taking a character: begun, over (`DisDLC07SeqEvent_NPCPulled`: Daud's)
    for out in std::mem::take(&mut vm.npc_pulled) {
        for ev in class_ops(&vm.g, "DisDLC07SeqEvent_NPCPulled") {
            vm.event(ev, out, Some(Val::Player));
        }
    }
    // Windblast striking someone (`DisSeqEvent_Windblasted`: pushed, or thrown hard)
    for h in hits.read() {
        if h.kind != crate::gameplay::HitKind::Windblast {
            continue;
        }
        let Some(&a) = npcs.get(h.npc).ok().and_then(|(_, _, f, _)| vm.spawner_actor.get(&f.0)) else { continue };
        vm.actor_event(a, &["DisSeqEvent_Windblasted"], OutSel::Desc(if h.damage > 30.0 { "Thrown" } else { "Pushed" }), Some(Val::Player));
    }
    // spawns (what the scripts have under way is done first: the level's own start-up chains are
    // over before its characters are there to be told of. Coldridge picks its prisoner's cell as
    // the level loads and moves her to it as she spawns; before, the shorter chain ran first, her
    // cell not yet picked, and she stayed at her spawner whichever it was)
    if !spawned.is_empty() {
        vm.pump();
    }
    for s in spawned.read() {
        if let Some(&a) = vm.spawner_actor.get(&s.spawner) {
            vm.actor_event(a, &["DisSeqEvent_Spawned"], OutSel::Index(0), Some(Val::Actor(a)));
        }
    }
    // (or refused: its event's "Failed", its op's)
    for o in outcomes.read() {
        vm.spawn_outcome(o.op, o.spawner, o.came);
        if let Some(&a) = vm.spawner_actor.get(&o.spawner).filter(|_| !o.came) {
            vm.actor_event(a, &["DisSeqEvent_Spawned"], OutSel::Desc("Failed"), Some(Val::Actor(a)));
        }
    }
    // NPC deaths, knock-outs, alerts, damage
    let mut combat = false;
    let mut seen = HashMap::new();
    for (e, npc, from, _) in &npcs {
        if npc.alert == Alert::Combat && !npc.is_down() {
            combat = true;
        }
        let now = (npc.mode, npc.alert, npc.health, npc.sees_player);
        seen.insert(e, now);

        let Some(&(mode0, alert0, health0, sees0)) = vm.npc_seen.get(&e) else { continue };
        let Some(&actor) = vm.spawner_actor.get(&from.0) else { continue };
        let who = Some(Val::Player);
        // Corvo seen (`DisSeqEvent_PawnSighted`: the Tower's return, the Overseers' outpost)
        if npc.sees_player && !sees0 && !npc.is_down() {
            vm.actor_event(actor, &["DisSeqEvent_PawnSighted"], OutSel::Index(0), who.clone());
        }
        // and heard (`DisSeqEvent_PlayerHeard`: the Bridge's guards, the kennel's dogs)
        // assassinated (`DisSeqEvent_Assassinated`): Started as they go into their part of the kill
        // (an assassination, a finisher, a drop kill), whatever they knew; Finished as it kills
        // them (as roshan's r614/blink research found the original fires it)
        let (in_kill, dropped) = assassin_marks.get(e).unwrap_or((false, false));
        if in_kill || dropped {
            if !vm.being_assassinated.contains_key(&e) {
                vm.being_assassinated.insert(e, false);
                vm.actor_event(actor, &["DisSeqEvent_Assassinated"], OutSel::Desc("Started"), who.clone());
                // (from above: `DisDLC06SeqEvent_DropAssassinate`, the hideout's "Message from the
                // Empress", a jump begun from the high ground first)
                if dropped {
                    for ev in class_ops(&vm.g, "DisDLC06SeqEvent_DropAssassinate") {
                        vm.event(ev, 0, Some(Val::Player));
                    }
                }
            }
            if npc.mode == Mode::Dead && vm.being_assassinated.insert(e, true) == Some(false) {
                vm.actor_event(actor, &["DisSeqEvent_Assassinated"], OutSel::Desc("Finished"), who.clone());
            }
        } else if !npc.is_down() {
            // (a kill broken off: another may start)
            vm.being_assassinated.remove(&e);
        }
        // a body come upon (`DisSeqEvent_CorpseDetected`: the Slaughterhouse's foreman)
        if npc.saw_body && !npc.is_down() && vm.npc_saw_body.insert(e) {
            vm.actor_event(actor, &["DisSeqEvent_CorpseDetected"], OutSel::Index(0), who.clone());
        }
        let heard = vm.npc_heard.insert(e, npc.heard_player).unwrap_or(npc.heard_player);
        if npc.heard_player > heard && !npc.is_down() {
            vm.actor_event(actor, &["DisSeqEvent_PlayerHeard"], OutSel::Index(0), who.clone());
            for ev in class_ops(&vm.g, "DisSeqEvent_PlayerHeard").into_iter().filter(|&ev| !vm.g.ops[ev as usize].props.contains_key("Originator")).collect::<Vec<_>>() {
                vm.event(ev, 0, Some(Val::Actor(actor)));
            }
        }
        if npc.mode != mode0 {
            // choked from behind (`DisSeqEvt_Choke`: started, won when they go limp, lost when
            // they break free), and looking into something (`DisSeqEvent_Investigate`)
            let choke = match (mode0, npc.mode) {
                (_, Mode::Choked) => Some("Started"),
                (Mode::Choked, Mode::Unconscious | Mode::Dead) => Some("Win"),
                (Mode::Choked, _) => Some("Lose"),
                _ => None,
            };
            if let Some(out) = choke {
                vm.actor_event(actor, &["DisSeqEvt_Choke"], OutSel::Desc(out), Some(Val::Actor(actor)));
                for ev in class_ops(&vm.g, "DisSeqEvt_Choke").into_iter().filter(|&ev| !vm.g.ops[ev as usize].props.contains_key("Originator")).collect::<Vec<_>>() {
                    if let Some(i) = vm.output_index(ev, out) {
                        vm.event(ev, i, Some(Val::Actor(actor)));
                    }
                }
            }
            if npc.mode == Mode::Investigate {
                vm.actor_event(actor, &["DisSeqEvent_Investigate"], OutSel::Index(0), who.clone());
            }
            match npc.mode {
                Mode::Dead => {
                    if std::env::var_os("DH_DEATH_LOG").is_some() {
                        info!("death seen: {e:?} {} ({}) was {mode0:?} health {:.1}", npc.name, npc.pawn, npc.health);
                    }
                    vm.actor_event(actor, &["SeqEvent_Death"], OutSel::Index(0), who.clone());
                    vm.actor_event(actor, &["DisSeqEvent_NPCIncapacitated"], OutSel::Desc("Dead"), who.clone());
                }
                Mode::Unconscious => {
                    vm.actor_event(actor, &["DisSeqEvent_NPCIncapacitated"], OutSel::Desc("Asleep"), who.clone());
                    vm.actor_event(actor, &["DisSeqEvent_KnockedOut"], OutSel::Index(0), who.clone());
                }
                _ => {}
            }
        }
        if npc.alert != alert0 && npc.alert == Alert::Combat {
            vm.actor_event(actor, &["DisSeqEvent_Combat"], OutSel::Index(0), who.clone());
            // (turned on Daud: `DisDLC07SeqEvent_HostileToPlayer`, the Undine's crew failing the
            // mission while its task stands)
            if npc.hostile() {
                vm.actor_event(actor, &["DisDLC07SeqEvent_HostileToPlayer"], OutSel::Index(0), who.clone());
            }
        }
        // its attention stepping up or down (`DisSeqEvent_AttentionIncreasedTo` / `DecreasedTo`):
        // each level it passes fires its own, as the original's level stepper does them one at
        // a time (0x00B26B30, decoded for this rewrite). Head track and turn to face too; a
        // decrease without a level, all the way down
        let attn0 = vm.npc_attn.insert(e, npc.attn_level).unwrap_or(npc.attn_level);
        if npc.attn_level != attn0 && !npc.is_down() {
            let name = |l: u8| match l {
                1 => "DAL_HeadTrack",
                2 => "DAL_TurnToFace",
                3 => "DAL_Investigate",
                4 => "DAL_Busted",
                _ => "DAL_None",
            };
            let up = npc.attn_level > attn0;
            let steps: Vec<u8> = if up { (attn0 + 1..=npc.attn_level).collect() } else { (npc.attn_level..attn0).rev().collect() };
            for l in steps {
                for ev in vm.events_of.get(&actor).cloned().unwrap_or_default() {
                    let op = &vm.g.ops[ev as usize];
                    // (the story packs' own: an output for each level, Unaware to Busted)
                    let per_level = if up { "DisDLC06SeqEvent_AttentionIncreasedTo" } else { "DisDLC06SeqEvent_AttentionDecreasedTo" };
                    if op.class == per_level {
                        if (l as usize) < op.outputs.len() {
                            vm.event(ev, l as usize, who.clone());
                        }
                        continue;
                    }
                    let mine = if up {
                        op.class == "DisSeqEvent_AttentionIncreasedTo"
                    } else {
                        op.class == "DisSeqEvent_AttentionDecreasedTo"
                    };
                    if !mine {
                        continue;
                    }
                    let fits = match op.props.get("m_eAttentionLevel") {
                        Some(KVal::Str(want)) => want == name(l),
                        _ => !up && l == 0,
                    };
                    if fits {
                        vm.event(ev, 0, who.clone());
                    }
                }
            }
        }
        // hurt by something other than a blow of known type (a fall, a trap): of no
        // particular type
        if npc.health < health0 - 0.1 && vm.recent_hits.get(&e).is_none_or(|t| vm.time - t > 0.5) && vm.scripted_hurt.get(&actor).is_none_or(|t| vm.time - t > 0.5) {
            vm.take_damage(actor, "DishonoredDamageType", health0 - npc.health, true);
        }
    }
    vm.npc_seen = seen;
    if combat != vm.player_combat {
        vm.player_combat = combat;
        for ev in class_ops(&vm.g, "DisSeqEvent_PlayerCombat") {
            vm.event(ev, if combat { 0 } else { 1 }, None);
        }
    }
    // the player used something
    for u in used.read() {
        match u {
            Interaction::Corpse { spawner, what } => {
                if let Some(&a) = vm.spawner_actor.get(spawner) {
                    vm.actor_event(a, &["DisSeqEvent_Corpse"], OutSel::Index(*what as usize), Some(Val::Player));
                }
            }
            Interaction::Pickup(p, made) => {
                // (a factory's: the point it was made at stands for it)
                if let Some(a) = made.or_else(|| vm.pickup_actor.get(p).copied()) {
                    vm.actor_event(a, &["DisSeqEvent_PickupPickedUp"], OutSel::Index(0), Some(Val::Player));
                    vm.interacted(a);
                    let seers: Vec<u32> = npcs.iter().filter(|(_, n, _, _)| !n.is_down() && n.sees_player).map(|(_, _, f, _)| f.0).collect();
                    vm.witnessed(a, &seers);
                }
            }
            Interaction::Door { instance, opened, cw } => {
                for a in vm.instance_actor.get(instance).cloned().unwrap_or_default() {
                    if *opened {
                        vm.door_open.insert(a, *cw);
                    } else {
                        vm.door_open.remove(&a);
                    }
                    let d = match (opened, cw) {
                        (true, true) => "OpenCW",
                        (true, false) => "OpenCCW",
                        (false, true) => "CloseCW",
                        (false, false) => "CloseCCW",
                    };
                    vm.actor_event(a, &["DisSeqEvent_Used"], OutSel::Desc(d), Some(Val::Player));
                    vm.actor_event(a, &["DisSeqEvent_Door"], OutSel::Desc(if *opened { "Opened" } else { "Closed" }), Some(Val::Player));
                    vm.interacted(a);
                }
            }
            Interaction::DoorSlam { instance, cw } => {
                for a in vm.instance_actor.get(instance).cloned().unwrap_or_default() {
                    vm.door_open.insert(a, *cw);
                    vm.actor_event(a, &["DisSeqEvent_Used"], OutSel::Desc(if *cw { "SlamOpenCW" } else { "SlamOpenCCW" }), None);
                    vm.actor_event(a, &["DisSeqEvent_Door"], OutSel::Desc("Opened"), None);
                }
            }
            Interaction::Keyhole { instance, used } => {
                for a in vm.instance_actor.get(instance).cloned().unwrap_or_default() {
                    let out = if *used { OutSel::Index(0) } else { OutSel::Desc("Unused") };
                    vm.actor_event(a, &["DisSeqEvent_KeyHoleUsed"], out, Some(Val::Player));
                }
            }
            Interaction::Tripwire(t) => {
                let actors: Vec<u32> = vm.g.actors.iter().enumerate().filter(|(_, a)| a.trap == Some(*t)).map(|(i, _)| i as u32).collect();
                for a in actors {
                    // (every output: "Tripped" and "Deactivated", the wire's `FireGeneratedEvents`
                    // as roshan's r614/blink research decoded it)
                    vm.actor_event(a, &["DisSeqEvent_Tripwire"], OutSel::All, Some(Val::Player));
                }
            }
            // (a door unlocked with its key: its scripts hear it, `DisSeqEvent_Lock` "Unlocked":
            // Emily's room at the Lighthouse, whose unlocking starts the way to her rescue)
            Interaction::DoorUnlocked(instance) => {
                for a in vm.instance_actor.get(instance).cloned().unwrap_or_default() {
                    vm.actor_event(a, &["DisSeqEvent_Lock"], OutSel::Desc("Unlocked"), Some(Val::Player));
                }
            }
            Interaction::DoorLocked(instance) => {
                for a in vm.instance_actor.get(instance).cloned().unwrap_or_default() {
                    vm.actor_event(a, &["DisSeqEvent_Used"], OutSel::Desc("Used But Locked"), Some(Val::Player));
                    vm.actor_event(a, &["DisSeqEvent_KeyHoleUsed"], OutSel::Index(0), Some(Val::Player));
                }
            }
            // (one of the scripts' own, locked: "Used But Locked", nothing else)
            Interaction::Usable(a, _) if vm.scripted_locked.contains(a) => {
                vm.actor_event(*a, &["DisSeqEvent_Used"], OutSel::Desc("Used But Locked"), Some(Val::Player));
            }
            Interaction::Usable(a, stage) => {
                // (the stage's own output, as the original fires `m_iActiveStage`: a hatch's
                // "Close" stage fires "Close")
                vm.used_out(*a, *stage);
                vm.actor_event(*a, &["SeqEvent_Used", "DisSeqEvent_Interact"], OutSel::Index(0), Some(Val::Player));
                vm.interacted(*a);
                // done before someone's eyes (`DisSeqEvent_WitnessedInteraction`: Coldridge's
                // guards turning on Daud when they see him at the cell levers)
                if npcs.iter().any(|(_, n, _, _)| !n.is_down() && n.sees_player) {
                    for ev in class_ops(&vm.g, "DisSeqEvent_WitnessedInteraction") {
                        vm.write(ev, "InteractedObject", Val::Actor(*a));
                        vm.write(ev, "InteractingPawn", Val::Player);
                        vm.event(ev, 0, Some(Val::Player));
                    }
                    let seers: Vec<u32> = npcs.iter().filter(|(_, n, _, _)| !n.is_down() && n.sees_player).map(|(_, _, f, _)| f.0).collect();
                    vm.witnessed(*a, &seers);
                }
                // characters answer from their dialogue
                vm.talk(*a);
            }
            Interaction::UsableOut { actor, out } => vm.used_out(*actor, *out),
            Interaction::UsableLock { actor, locked } => {
                if !*locked {
                    vm.scripted_locked.remove(actor);
                }
                vm.actor_event(*actor, &["DisSeqEvent_Lock"], OutSel::Desc(if *locked { "Locked" } else { "Unlocked" }), Some(Val::Player));
            }
            Interaction::Knocked { instance, speed } => {
                for a in vm.instance_actor.get(instance).cloned().unwrap_or_default() {
                    for ev in vm.events_of.get(&a).cloned().unwrap_or_default() {
                        // (a thing thrown against a wall: `SeqEvent_HitWall`)
                        if vm.g.ops[ev as usize].class == "SeqEvent_HitWall" {
                            vm.event(ev, 0, None);
                            continue;
                        }
                        if vm.g.ops[ev as usize].class != "SeqEvent_RigidBodyCollision" {
                            continue;
                        }
                        // (UE units)
                        let min = vm.pf(ev, "MinCollisionVelocity").unwrap_or(0.0) / 100.0;
                        if *speed >= min {
                            vm.event(ev, 0, None);
                        }
                    }
                }
            }
            Interaction::BrokenStep { instance, out } => {
                for a in vm.instance_actor.get(instance).cloned().unwrap_or_default() {
                    vm.actor_event(a, &["DisSeqEvent_BreakableBroken"], OutSel::Index(*out), Some(Val::Player));
                }
            }
            Interaction::Movable { instance, broken } => {
                for a in vm.instance_actor.get(instance).cloned().unwrap_or_default() {
                    if *broken {
                        vm.actor_event(a, &["DisSeqEvent_BreakableBroken"], OutSel::Index(0), Some(Val::Player));
                        // a whale oil tank blown up (the scripts count them; the Hound Pits' comment on it)
                        vm.actor_event(a, &["DisSeqEvent_WhaleOilBattery"], OutSel::Desc("Destroyed"), Some(Val::Player));
                    } else {
                        vm.actor_event(a, &["DisSeqEvent_MovablePickedUp"], OutSel::Index(0), Some(Val::Player));
                    }
                }
            }
            Interaction::Distracted { distractor, at, spawner, out } => {
                let a = vm
                    .g
                    .actors
                    .iter()
                    .enumerate()
                    .filter(|(_, ka)| ka.name == *distractor)
                    .min_by(|x, y| Vec3::from(x.1.position).distance(*at).total_cmp(&Vec3::from(y.1.position).distance(*at)))
                    .map(|(i, _)| i as u32);
                if let Some(a) = a {
                    let pawn = vm.spawner_actor.get(spawner).map(|x| Val::Actor(*x));
                    for ev in vm.events_of.get(&a).cloned().unwrap_or_default() {
                        if vm.g.ops[ev as usize].class != "DisSeqEvent_Distracted" {
                            continue;
                        }
                        if let Some(p) = &pawn {
                            vm.write(ev, "DistractedPawn", p.clone());
                        }
                        if let Some(i) = vm.output_index(ev, out) {
                            vm.event(ev, i, pawn.clone());
                        }
                    }
                }
            }
            Interaction::Receptacle { actor, at, plugged } => {
                // (sublevels reuse names: the nearest of that name)
                let a = vm
                    .g
                    .actors
                    .iter()
                    .enumerate()
                    .filter(|(_, ka)| ka.name == *actor)
                    .min_by(|x, y| Vec3::from(x.1.position).distance(*at).total_cmp(&Vec3::from(y.1.position).distance(*at)))
                    .map(|(i, _)| i as u32);
                if let Some(a) = a {
                    vm.actor_event(a, &["DisSeqEvent_WhaleOilReceptacle"], OutSel::Desc(if *plugged { "Plugged" } else { "Unplugged" }), Some(Val::Player));
                }
            }
        }
    }
}

/// Events nothing in the game sets off, as in the original: `SeqEvent_Console` (the
/// developers' console) and `SeqEvent_AnimNotify` (the maps' two only reach `SeqAct_Log`).
pub const UNFIRED_EVENTS: [&str; 2] = ["SeqEvent_Console", "SeqEvent_AnimNotify"];

/// `DisTweaks_PlayerStats.EDisPlayerStat`, in its order.
pub const PLAYER_STATS: [&str; 41] = [
    "ePlayerStat_NumKills",
    "ePlayerStat_NumAssassinations",
    "ePlayerStat_NumFlees",
    "ePlayerStat_NumAlarmsTriggered",
    "ePlayerStat_NumCorpsesDiscovered",
    "ePlayerStat_NumExplosions",
    "ePlayerStat_NumRatsSummoned",
    "ePlayerStat_LongestDistanceFallen",
    "ePlayerStat_AssassinationTargetKilled",
    "ePlayerStat_AmountStolen",
    "ePlayerStat_NPCsAlerted",
    "ePlayerStat_PowersAcquired",
    "ePlayerStat_UnawareKill",
    "ePlayerStat_SameFactionKill",
    "ePlayerStat_DropKill",
    "ePlayerStat_MercyKill",
    "ePlayerStat_Suicide",
    "ePlayerStat_TimePossessing",
    "ePlayerStat_DistanceTravelled",
    "ePlayerStat_UpgradesAcquired",
    "ePlayerStat_ItemsCollected",
    "ePlayerStat_MaxPursuersCountEscaped",
    "ePlayerStat_MaxSimultaneousEnemyCountKilled",
    "ePlayerStat_FishPossessed",
    "ePlayerStat_GrenadeThrowbackKill",
    "ePlayerStat_RatTunnelUsed",
    "ePlayerStat_ChaosScore",
    "ePlayerStat_ChaosLevel",
    "ePlayerStat_HostileKill",
    "ePlayerStat_HostilePutToSleep",
    "ePlayerStat_CivilianKill",
    "ePlayerStat_CivilianPutToSleep",
    "ePlayerStat_NPCsEscapedFrom",
    "ePlayerStat_GoldFound",
    "ePlayerStat_RuneFound",
    "ePlayerStat_BoneCharmFound",
    "ePlayerStat_OutsiderShrineFound",
    "ePlayerStat_SokolovPaintingFound",
    "ePlayerStat_ArcMineBasedOnRatKill",
    "ePlayerStat_CrackedCharmFound",
    "ePlayerStat_DamageTakenByPullLiftShield",
];

/// The spawner a target names (a spawner actor, or the pawn it made).
fn actor_spawner(g: &Graph, v: &Val) -> Option<u32> {
    match v {
        Val::Actor(a) => g.actors.get(*a as usize)?.spawner,
        Val::List(l) => l.iter().find_map(|x| actor_spawner(g, x)),
        _ => None,
    }
}

/// What `more_events` remembers between frames.
#[derive(Default)]
struct MoreState {
    asleep: HashSet<u32>,
    sheathed: bool,
    has: HashMap<u32, bool>,
    climbing: Option<u32>,
    held: Option<Entity>,
    walls: HashMap<String, (bool, bool)>,
    actor_by_name: HashMap<String, u32>,
}

/// Whether an event answers for an actor: its own (`Originator`, or attached to it), or one
/// listening to everyone (neither).
fn event_for(vm: &Vm, ev: u32, actor: Option<u32>) -> bool {
    let own = vm.events_of.iter().any(|(_, evs)| evs.contains(&ev));
    match actor {
        Some(a) => !own || vm.events_of.get(&a).is_some_and(|evs| evs.contains(&ev)),
        None => !own,
    }
}

/// More of the world the scripts hear: characters put to sleep (`DisSeqEvent_PutToSleep`),
/// Corvo holstering his weapon (`DisSeqEvent_PlayerHolsterWeapon`) and his weapons changing
/// (`DisSeqEvent_PlayerInventoryChanged`), his climbs (`DisSeqEvent_Climb`), props he drops
/// (`DisSeqEvent_MovableDropped`), Whalers' teleports (`DisSeqEvent_TeleportSpell`), particle
/// events (`SeqEvent_ParticleEvent`: the fireworks' launches and bursts) and walls of light
/// (`DisSeqEvent_WallOfLight`).
#[allow(clippy::too_many_arguments)]
fn more_events(
    mut vm: ResMut<Vm>,
    mut st: Local<MoreState>,
    npcs: Query<(&Npc, &FromSpawner)>,
    stats: Res<crate::gameplay::PlayerStats>,
    (climb, climbables): (Res<crate::climb::Climb>, Res<crate::climb::Climbables>),
    (held, props, level): (Res<crate::props::Held>, Query<&crate::props::Prop>, Option<Res<LevelInfo>>),
    (mut teleports, mut pfx, mut fled): (MessageReader<crate::teleport::Teleported>, MessageReader<crate::particles::ParticleEventFired>, MessageReader<crate::aiworld::FleePointReached>),
    mut devices: ResMut<crate::security::Devices>,
) {
    let vm = &mut *vm;
    // put to sleep: asleep now, not before
    let mut asleep = HashSet::new();
    for (n, f) in &npcs {
        if n.mode == crate::npc::Mode::Unconscious {
            asleep.insert(f.0);
        }
    }
    let evs = class_ops(&vm.g, "DisSeqEvent_PutToSleep");
    for s in asleep.difference(&st.asleep).copied().collect::<Vec<_>>() {
        let a = vm.spawner_actor.get(&s).copied();
        for &ev in &evs {
            if event_for(vm, ev, a) {
                if let Some(a) = a {
                    vm.write(ev, "Sleeping Pawn", Val::Actor(a));
                }
                vm.event(ev, 0, a.map(Val::Actor));
            }
        }
    }
    st.asleep = asleep;
    // the weapon holstered
    if stats.sheathed && !st.sheathed {
        for ev in class_ops(&vm.g, "DisSeqEvent_PlayerHolsterWeapon") {
            vm.event(ev, 0, Some(Val::Player));
        }
    }
    st.sheathed = stats.sheathed;
    // his weapons: received, lost (`m_pItemType`)
    for ev in class_ops(&vm.g, "DisSeqEvent_PlayerInventoryChanged") {
        let ty = vm.ps(ev, "m_pItemType").unwrap_or_default().to_ascii_lowercase();
        let has = if ty.contains("sword") {
            !stats.unarmed
        } else if ty.contains("crossbow") {
            stats.weapons && !stats.no_crossbow
        } else if ty.contains("pistol") {
            stats.weapons
        } else {
            let short = ty.rsplit('.').next().unwrap_or(&ty).to_string();
            stats.items.iter().any(|(k, n)| *n > 0 && k.to_ascii_lowercase().contains(&short))
        };
        match st.has.insert(ev, has) {
            Some(was) if was != has => {
                vm.event(ev, if has { 0 } else { 1 }, Some(Val::Player));
            }
            _ => {}
        }
    }
    // climbing: started, finished
    let on = climb.on.and_then(|i| climbables.instance(i));
    if on != st.climbing {
        if let Some(inst) = st.climbing {
            for a in vm.instance_actor.get(&inst).cloned().unwrap_or_default() {
                vm.actor_event(a, &["DisSeqEvent_Climb"], OutSel::Desc("Finish"), Some(Val::Player));
            }
        }
        if let Some(inst) = on {
            for a in vm.instance_actor.get(&inst).cloned().unwrap_or_default() {
                vm.actor_event(a, &["DisSeqEvent_Climb"], OutSel::Desc("Start"), Some(Val::Player));
            }
        }
        st.climbing = on;
    }
    // a prop let go of
    if held.0 != st.held {
        if let Some(e) = st.held.filter(|_| held.0.is_none()) {
            let inst = props.get(e).ok().and_then(|p| level.as_ref()?.scene.movables.get(p.index).map(|m| m.instance));
            let actor = inst.and_then(|i| vm.instance_actor.get(&i).and_then(|v| v.first().copied()));
            for ev in class_ops(&vm.g, "DisSeqEvent_MovableDropped") {
                if event_for(vm, ev, actor) {
                    vm.event(ev, 0, Some(Val::Player));
                }
            }
        }
        st.held = held.0;
    }
    // Whalers' teleports: gone, back
    for t in teleports.read() {
        let a = vm.spawner_actor.get(&t.spawner).copied();
        for ev in class_ops(&vm.g, "DisSeqEvent_TeleportSpell") {
            if event_for(vm, ev, a) {
                if let Some(i) = vm.output_index(ev, if t.there { "Reappearance" } else { "Disappearance" }) {
                    vm.event(ev, i, a.map(Val::Actor));
                }
            }
        }
    }
    // a fleeing character at a flee point (`DisSeqEvent_FleepointReached`, the point's)
    for f in fled.read() {
        let Some(&a) = st.actor_by_name.get(&f.point) else { continue };
        let who = vm.spawner_actor.get(&f.spawner).copied().map(Val::Actor);
        vm.actor_event(a, &["DisSeqEvent_FleepointReached"], OutSel::Index(0), who);
    }
    // particle events, by name
    let pfx_log = std::env::var("DH_PFX_EVENT_LOG").is_ok();
    for e in pfx.read() {
        let Some(&a) = vm.particle_actor.get(&e.index) else { continue };
        if pfx_log {
            info!("particle event {} on {}", e.name, vm.g.actors[a as usize].name);
        }
        for ev in vm.events_of.get(&a).cloned().unwrap_or_default() {
            if vm.g.ops[ev as usize].class == "SeqEvent_ParticleEvent" {
                if let Some(i) = vm.output_index(ev, &e.name) {
                    vm.event(ev, i, None);
                }
            }
        }
    }
    // walls of light: on, off, their polarity, a strike
    if st.actor_by_name.is_empty() {
        st.actor_by_name = vm.g.actors.iter().enumerate().map(|(i, a)| (a.name.clone(), i as u32)).collect();
    }
    let walls: Vec<String> = devices.list.iter().filter(|d| d.wall_face().is_some()).map(|d| d.def.actor.clone()).collect();
    for name in walls {
        let Some(now) = devices.state(&name) else { continue };
        let Some(&a) = st.actor_by_name.get(&name) else { continue };
        match st.walls.insert(name, now) {
            Some(was) if was != now => {
                if was.0 != now.0 {
                    vm.actor_event(a, &["DisSeqEvent_WallOfLight"], OutSel::Desc(if now.0 { "Activated" } else { "Deactivated" }), Some(Val::Player));
                }
                if was.1 != now.1 {
                    vm.actor_event(a, &["DisSeqEvent_WallOfLight"], OutSel::Desc(if now.1 { "Reversed Polarity" } else { "Default Polarity" }), Some(Val::Player));
                }
            }
            _ => {}
        }
    }
    for name in std::mem::take(&mut devices.wall_kills) {
        if let Some(&a) = st.actor_by_name.get(&name) {
            vm.actor_event(a, &["DisSeqEvent_WallOfLight"], OutSel::Desc("Kill Effect Activated"), None);
            vm.actor_event(a, &["DisSeqEvent_WallOfLight"], OutSel::Desc("Kill Effect Deactivated"), None);
        }
    }
}

/// What a character would be at, scenes aside: the slot of its brain's behaviour
/// (`EAISlot`: Notice 3, Search 5, React 7, Combat 11, Panic 15, a firm go-to 17), whether it
/// reels from a blow, and whether its body is no more its own (down, choked, caught, thrown,
/// possessed: the states entering which cancels a scene, `m_bCancelSoireeUponEntry`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Call {
    pub slot: u8,
    pub reels: bool,
    pub taken: bool,
    /// its brain holds scenes above its fighting (`TweaksBehavior_Soiree_Comply`)
    pub comply: bool,
}

/// Whether a conversation is one the scripts or the player begin (the hooks of the
/// `GameplayImportant` fire group, 0x00C8D820): a speaker turning to fight ends it only where it
/// holds its speakers or is told so (0x00CA4DE0).
fn scripted_talk(tree: &dhcook::format::KDialogTree, conv: u32) -> bool {
    use dhcook::format::KDialogNodeKind as K;
    const HOOKS: [&str; 4] = ["DDH_KISMET_ACTIVATED", "DDH_PLAYER_USED", "DDH_PLAYER_APPROACHES", "DDH_PLAYER_APPROACHES_RADIAL"];
    let mut todo: Vec<usize> = tree.nodes.iter().enumerate().filter(|(_, n)| matches!(&n.kind, K::Hook { hook, .. } if HOOKS.contains(&hook.as_str()))).map(|(i, _)| i).collect();
    let mut seen = HashSet::new();
    while let Some(i) = todo.pop() {
        if !seen.insert(i) {
            continue;
        }
        let Some(n) = tree.nodes.get(i) else { continue };
        if matches!(n.kind, K::Conversation(c) if c as u32 == conv) {
            return true;
        }
        todo.extend(n.outs.iter().filter(|o| **o >= 0).map(|o| *o as usize));
    }
    false
}

/// Whether a scene's characters are called from it: its behaviour sits in the slot of its
/// `m_AIBehaviorPriority` (high, unless told: Perform 4, or Comply 17 in a few brains; low: Act
/// 2), and one in a higher slot takes the character (0x00B17100).
fn scene_broken(g: &Graph, op: u32, m: &dhcook::format::KMatinee, binds: &[(u32, Vec<u32>)], calls: &HashMap<u32, Call>) -> bool {
    let low = matches!(g.ops[op as usize].props.get("m_AIBehaviorPriority"), Some(KVal::Str(p)) if p == "ESAP_LowPriority" || p == "ESAP_Distractor");
    m.groups.iter().enumerate().filter(|(_, gr)| (gr.ai || !gr.stage_mark.is_empty()) && !gr.player && !gr.keeps).any(|(gi, gr)| {
        binds.iter().filter(|b| b.0 == gi as u32).flat_map(|b| &b.1).filter_map(|a| calls.get(a)).any(|c| {
            let slot = match (low, c.comply) {
                (true, _) => 2,
                (_, true) => 17,
                _ => 4,
            };
            c.taken || c.reels && !gr.unhurt || c.slot > slot
        })
    })
}

/// A scene's sections (`InterpTrackSoireeControl`): start, length, pin, and its ways (paused,
/// let go at once, loops by itself; `KTrack::PinModes`, else looped till its pin).
fn pin_sections(m: &dhcook::format::KMatinee) -> Vec<(f32, f32, String, (bool, bool, u32))> {
    use dhcook::format::KTrack;
    let mut out = Vec::new();
    for gr in &m.groups {
        for (j, tr) in gr.tracks.iter().enumerate() {
            let KTrack::Pins(pins) = tr else { continue };
            let modes = match gr.tracks.get(j + 1) {
                Some(KTrack::PinModes(m)) => m.as_slice(),
                _ => &[],
            };
            for (i, (s, len, pin)) in pins.iter().enumerate() {
                out.push((*s, *len, pin.clone(), modes.get(i).copied().unwrap_or((false, false, 0))));
            }
        }
    }
    out
}

fn class_ops(g: &Graph, class: &str) -> Vec<u32> {
    g.ops.iter().enumerate().filter(|(_, o)| o.class == class).map(|(i, _)| i as u32).collect()
}

/// `DisSeqEvent_PowerUsed`'s output for a power used at a level: "Blink 1", "Windblast 2"
/// (the power's name and its level, 1 or 2).
fn power_used_output(op: &dhcook::format::KOp, power: &str, level: u8) -> Option<usize> {
    let want = format!("{power} {}", level.clamp(1, 2));
    op.outputs.iter().position(|o| o.desc.eq_ignore_ascii_case(&want))
}

#[cfg(test)]
mod power_used_tests {
    #[test]
    fn a_power_used_sets_off_its_own_output_at_its_level() {
        let names = ["DarkVision 1", "DarkVision 2", "BendTime 1", "BendTime 2", "Blink 1", "Blink 2", "Windblast 1", "Windblast 2"];
        let op = dhcook::format::KOp { outputs: names.iter().map(|d| dhcook::format::KOutput { desc: d.to_string(), ..Default::default() }).collect(), ..Default::default() };
        assert_eq!(super::power_used_output(&op, "Blink", 1), Some(4));
        assert_eq!(super::power_used_output(&op, "Windblast", 2), Some(7));
        assert_eq!(super::power_used_output(&op, "BendTime", 0), Some(2), "unlevelled reads as level 1");
        assert_eq!(super::power_used_output(&op, "Possess", 1), None);
    }
}

/// Whether an op goes on at Corvo's pace through bent time (its `m_bAlwaysOutOfBendTime`).
fn out_of_bend(g: &Graph, op: u32) -> bool {
    g.ops.get(op as usize).is_some_and(|o| matches!(o.props.get("m_bAlwaysOutOfBendTime"), Some(KVal::Bool(true))))
}

fn run(time: Res<Time>, tc: Res<crate::gameplay::TimeControl>, mut vm: ResMut<Vm>, scenes: Option<Res<crate::matinee::MatineeState>>) {
    if let Some(s) = scenes {
        vm.holds.clone_from(&s.holds);
    }
    vm.pump();
    vm.tick_dilated(time.delta_secs(), tc.world_scale(), tc.own_scale());
    vm.pump();
}

/// Apply what the scripts asked for.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn apply_effects(
    mut commands: Commands,
    mut vm: ResMut<Vm>,
    mut ui: ResMut<ScriptUi>,
    mut msgs: ResMut<HudMessages>,
    mut stats: ResMut<PlayerStats>,
    mut spawn: MessageWriter<SpawnRequest>,
    mut player: Query<(&mut Transform, &mut Player)>,
    mut npcs: Query<(Entity, &mut Npc, &FromSpawner, &mut Transform), Without<Player>>,
    mut instances: Query<(&LevelInstance, &mut Visibility, Option<&mut Door>), (Without<Player>, Without<Npc>)>,
    mut lights: Query<(&LevelLight, &mut Visibility), (Without<LevelInstance>, Without<Player>, Without<Npc>)>,
    pickups: Query<(Entity, &Pickup)>,
    (mut sounds, mut ambients, mut travel, mut store): (MessageWriter<crate::audio::PostEvent>, ResMut<crate::audio::Ambients>, MessageWriter<crate::mission::TravelRequest>, MessageWriter<crate::store::OpenStore>),
    level: Option<Res<LevelInfo>>,
    (stream_cols, mut fog, mut autosave, mut choice, mut emitters, mut plog, mut patrols): (
        Query<(&LevelInstance, &crate::level::InstanceCollider)>,
        ResMut<crate::fog::FogState>,
        MessageWriter<crate::save::SaveRequest>,
        ResMut<crate::choice::Choice>,
        Query<&mut crate::particles::ParticleEmitter>,
        ResMut<crate::pickuplog::PickupLog>,
        ResMut<crate::patrol::Patrols>,
    ),
    mut captures: ResMut<crate::reflections::Captures>,
) {
    if std::mem::take(&mut vm.clear_tutorials) {
        msgs.clear_tutorials();
    }
    if vm.effects.is_empty() {
        return;
    }
    let effects = std::mem::take(&mut vm.effects);
    let g = vm.g.clone();
    for e in effects {
        let actor = |v: &Val| if let Val::Actor(a) = v { g.actors.get(*a as usize) } else { None };
        let voice = matches!(e, Effect::Voice(..));
        match e {
            Effect::Spawn { spawner, op, unseen } => {
                spawn.write(SpawnRequest { spawner, op: Some(op), unseen });
            }
            Effect::Post(op, secs) => {
                // the level's settings with the op's fields
                let post = op.and_then(|(op, weight)| {
                    let level = level.as_ref()?;
                    let mut p = level.scene.post;
                    if let Some(KVal::List(fields)) = g.ops.get(op as usize).and_then(|o| o.props.get("pp_fields")) {
                        let fields: Vec<(String, Vec<f32>)> = fields
                            .iter()
                            .filter_map(|f| {
                                let KVal::List(l) = f else { return None };
                                let Some(KVal::Str(name)) = l.first() else { return None };
                                Some((name.clone(), l[1..].iter().filter_map(|x| if let KVal::Float(x) = x { Some(*x) } else { None }).collect()))
                            })
                            .collect();
                        crate::postfx::apply_fields(&mut p, fields.iter().map(|(n, v)| (n.as_str(), v.as_slice())));
                    }
                    Some(((1000 + op) | ((weight * 255.0) as u32) << 20, level.scene.post.toward(&p, weight)))
                });
                commands.queue(move |w: &mut World| {
                    let mut sp = w.resource_mut::<crate::postfx::ScriptPost>();
                    sp.0 = post;
                    sp.1 = secs.max(0.0);
                });
            }
            Effect::Movie(name) => {
                commands.queue(move |w: &mut World| match name {
                    Some(name) => {
                        w.write_message(crate::movie::PlayMovie { name, looping: false, skippable: false, layer: crate::movie::MovieLayer::Fullscreen });
                    }
                    None => {
                        w.write_message(crate::movie::StopMovie);
                    }
                });
            }
            Effect::Sound(ev, at) | Effect::Voice(ev, at) => {
                if std::env::var("DH_AUDIO_LOG").is_ok() {
                    info!("audio: script posts {ev}");
                }
                // a character speaks from where it is now
                let pos = at.as_ref().and_then(|v| actor(v)).map(|a| {
                    a.spawner
                        .and_then(|s| npcs.iter().find(|(_, _, f, _)| f.0 == s).map(|(_, _, _, t)| t.translation + Vec3::Y * 0.6))
                        .unwrap_or(Vec3::from(a.position))
                });
                // a character's line: its jaw follows
                let speaker = at.as_ref().and_then(|v| actor(v)).and_then(|a| a.spawner).and_then(|s| npcs.iter().find(|(_, _, f, _)| f.0 == s).map(|x| x.0));
                if std::env::var("DH_AUDIO_LOG").is_ok() && voice {
                    info!("audio: line {ev} by {:?} ({:?})", speaker, at.as_ref().and_then(|v| actor(v)).map(|a| (a.name.clone(), a.spawner)));
                }
                let post = crate::audio::PostEvent::named(&ev, pos);
                let post = if voice { post.voiced() } else { post };
                sounds.write(match speaker {
                    Some(e) => post.spoken_by(e),
                    None => post,
                });
            }
            Effect::Ambient(v, on) => {
                if let Some(i) = actor(&v).and_then(|a| a.sound) {
                    ambients.set_enabled(i as usize, on);
                } else if let Val::Actor(a) = v {
                    // a factory's sound (a PA speaker's hum), where it was made
                    if let Some(ev) = vm.factory_sounds.get(&a).cloned() {
                        let i = match vm.factory_ambients.get(&a) {
                            Some(&i) => i,
                            None => {
                                let i = ambients.add(&ev, Vec3::from(g.actors[a as usize].position));
                                vm.factory_ambients.insert(a, i);
                                i
                            }
                        };
                        ambients.set_enabled(i, on);
                        if std::env::var("DH_AUDIO_LOG").is_ok() {
                            info!("audio: factory sound {ev} at {} {}", g.actors[a as usize].name, if on { "on" } else { "off" });
                        }
                    }
                }
            }
            Effect::Power(name, level) => {
                info!("level scripts: power {name} -> level {level}");
                if level == 0 {
                    stats.powers.remove(&name);
                } else if stats.power(&name) < level {
                    stats.powers.insert(name, level);
                }
            }
            Effect::Store(tweak, op) => {
                store.write(crate::store::OpenStore(tweak, Some(op)));
            }
            Effect::Choice(op, options, title) => {
                choice.ask(op, options, title);
            }
            Effect::Hud(el, on) => {
                if on {
                    ui.hud_hidden.remove(&el);
                } else {
                    ui.hud_hidden.insert(el);
                }
            }
            Effect::HudAll(show) => {
                let show = show.unwrap_or(ui.hud_hidden.contains(HUD_ALL));
                if show {
                    ui.hud_hidden.remove(HUD_ALL);
                } else {
                    ui.hud_hidden.insert(HUD_ALL.to_string());
                }
            }
            Effect::Key(name) => {
                if !stats.keys.contains(&name) {
                    stats.keys.push(name.clone());
                    plog.add(name, Some("Key_Small"));
                }
            }
            Effect::TakeItem(path) => {
                // (journal notes are kept as `Group.Name`)
                let short = path.split_once('.').map(|x| x.1.to_string()).unwrap_or(path.clone());
                stats.notes.retain(|n| *n != short && *n != path);
                if let Some(c) = stats.items.get_mut(&short) {
                    *c = c.saturating_sub(1);
                }
            }
            Effect::AutoSave(mission) => {
                if mission.is_some() {
                    stats.mission_start = mission;
                }
                // (test runs leave the player's saves alone)
                if std::env::var("DH_SCRIPT").is_err() || std::env::var("DH_AUTOSAVE").is_ok() {
                    autosave.write(crate::save::SaveRequest(mission.map(|n| crate::save::MISSION_SLOT + n as usize).unwrap_or(crate::save::AUTOSAVE_SLOT)));
                }
            }
            Effect::Hide(v, h) => {
                let Some(a) = actor(&v) else { continue };
                for (li, mut vis, _) in &mut instances {
                    if a.instances.contains(&li.index) {
                        let hide = h.unwrap_or(*vis != Visibility::Hidden);
                        *vis = if hide { Visibility::Hidden } else { Visibility::Inherited };
                    }
                }
                if !a.particles.is_empty() {
                    for mut em in &mut emitters {
                        if a.particles.contains(&em.index) {
                            em.hidden = h.unwrap_or(!em.hidden);
                        }
                    }
                }
            }
            Effect::Destroy(v) => {
                let Some(a) = actor(&v) else { continue };
                if let Some(s) = a.spawner {
                    for (ne, _, from, _) in &npcs {
                        if from.0 == s {
                            commands.entity(ne).try_despawn();
                        }
                    }
                }
                // gone, its collision with it; and nothing to use any more (a lever, the outer
                // door once the bomb is set)
                for (li, mut vis, _) in &mut instances {
                    if a.instances.contains(&li.index) {
                        *vis = Visibility::Hidden;
                    }
                }
                for (li, col) in &stream_cols {
                    if a.instances.contains(&li.index) {
                        commands.entity(col.0).insert(bevy_rapier3d::prelude::ColliderDisabled);
                    }
                }
                // an emitter goes out (a fire blown out)
                if !a.particles.is_empty() {
                    for mut em in &mut emitters {
                        if a.particles.contains(&em.index) {
                            em.active = false;
                            em.hidden = true;
                        }
                    }
                }
                if let Val::Actor(ai) = v {
                    commands.queue(move |w: &mut World| {
                        let rigs: Vec<Entity> = w.query::<(Entity, &crate::usables::UsableRig)>().iter(w).filter(|(_, r)| r.actor() == Some(ai)).map(|(e, _)| e).collect();
                        for e in rigs {
                            w.entity_mut(e).remove::<crate::usables::UsableRig>();
                        }
                        let usables: Vec<Entity> = w.query::<(Entity, &crate::interact::Usable)>().iter(w).filter(|(_, u)| u.actor == ai).map(|(e, _)| e).collect();
                        for e in usables {
                            w.entity_mut(e).remove::<crate::interact::Usable>();
                        }
                    });
                }
                if let Some(p) = a.pickup {
                    for (pe, pk) in &pickups {
                        if pk.index == p {
                            for &m in &pk.entities {
                                commands.entity(m).try_despawn();
                            }
                            commands.entity(pe).try_despawn();
                        }
                    }
                }
            }
            Effect::Light(v, on) => {
                let Some(a) = actor(&v) else { continue };
                // a reflection's capture switched on or off (`SceneCaptureActor.OnToggle`: its
                // `SceneCapture.bEnabled`, as roshan's r614/blink research found; the sewers' and the
                // flooded streets' water, one plane at a time)
                if let Some(level) = level.as_ref() {
                    let mut hit = false;
                    for (i, r) in level.scene.reflections.iter().enumerate() {
                        if !r.actor.is_empty() && r.actor == a.name {
                            captures.set(i, on);
                            hit = true;
                        }
                    }
                    if hit {
                        continue;
                    }
                }
                // a route switched on or off (`DishonoredRoute.OnToggle`: `m_bIsActive`)
                // (of those of its name, the nearest: the sublevels repeat each other's names)
                let at = Vec3::from(a.position);
                if let Some(ri) = level.as_ref().and_then(|l| {
                    l.scene.routes.iter().enumerate().filter(|(_, r)| r.name == a.name).min_by(|x, y| Vec3::from(x.1.at).distance(at).total_cmp(&Vec3::from(y.1.at).distance(at))).map(|(ri, _)| ri)
                }) {
                    patrols.toggle(ri, on);
                    continue;
                }
                // fog layers switch too (`DisFog.OnToggle`)
                if let Some(f) = a.fog.and_then(|f| fog.enabled.get_mut(f as usize)) {
                    *f = on.unwrap_or(!*f);
                }
                for (ll, mut vis) in &mut lights {
                    if a.lights.contains(&ll.0) {
                        let show = on.unwrap_or(*vis == Visibility::Hidden);
                        *vis = if show { Visibility::Inherited } else { Visibility::Hidden };
                    }
                }
                // an emitter switches on (`ActivateSystem`: fireworks, a puff of smoke) or off
                if !a.particles.is_empty() {
                    for mut em in &mut emitters {
                        if a.particles.contains(&em.index) {
                            em.switch(on);
                        }
                    }
                }
            }
            Effect::Teleport(v, pos, yaw) => match v {
                Val::Player => {
                    if let Ok((mut t, mut p)) = player.single_mut() {
                        // (UE3 finds the pawn a spot out of the floor: points sit at or a little
                        // under it - the Prison cell's is 0.26 m down; the feet start 0.35 m up)
                        t.translation = pos + Vec3::Y * (crate::player::STAND_HALF + crate::player::RADIUS + 0.35);
                        p.yaw = yaw.unwrap_or(p.yaw);
                        p.velocity = Vec3::ZERO;
                    }
                }
                _ => {
                    let Some(s) = actor(&v).and_then(|a| a.spawner) else { continue };
                    for (_, mut npc, from, mut t) in &mut npcs {
                        if from.0 == s {
                            t.translation = pos + Vec3::Y * (crate::npc::NPC_CENTER + 0.05);
                            let yaw = yaw.unwrap_or(npc.yaw);
                            npc.yaw = yaw;
                            // (turned too: one a scene holds isn't turned to its yaw by its own
                            // steering, and the Empress's death played facing where she had
                            // stood before, 90 degrees from Corvo's arms)
                            t.rotation = Quat::from_rotation_y(yaw);
                        }
                    }
                }
            },
            Effect::Door(v, cmd) => {
                let Some(a) = actor(&v) else { continue };
                for (li, _, door) in &mut instances {
                    let Some(mut door) = door else { continue };
                    if !a.instances.contains(&li.index) {
                        continue;
                    }
                    match cmd {
                        DoorCmd::Open(cw) => {
                            door.locked = false;
                            door.dir = if cw { 1.0 } else { -1.0 };
                            door.target = 1.0;
                            // (the script's: not for the characters to close)
                            door.npc_opened = None;
                        }
                        DoorCmd::Close => door.target = 0.0,
                        DoorCmd::Lock => door.locked = true,
                        DoorCmd::Unlock => door.locked = false,
                    }
                }
            }
            Effect::Damage(v, amount, sleep, least) => match v {
                Val::Player => {
                    if sleep {
                    } else if amount >= 0.0 {
                        stats.take_damage(amount);
                    } else {
                        stats.health = (stats.health - amount).clamp(0.0, stats.max_health);
                    }
                }
                _ => {
                    let Some(s) = actor(&v).and_then(|a| a.spawner) else { continue };
                    for (e, mut npc, from, _) in &mut npcs {
                        if from.0 == s && !npc.is_down() {
                            // (asleep where they are, unharmed; before, the sleep's 1000 killed:
                            // Lizzy Stride died in Coldridge's pillory and the mission was lost)
                            if sleep {
                                npc.set_mode(Mode::Unconscious);
                                commands.entity(e).try_insert(crate::ragdoll::GoLimp::now(Vec3::ZERO, None));
                                continue;
                            }
                            npc.health = if amount > 0.0 { (npc.health - amount).max(least.unwrap_or(npc.min_health).min(npc.health)) } else { npc.health - amount };
                            if npc.health <= 0.0 {
                                npc.scripted_death = true;
                                npc.mode = Mode::Dead;
                            }
                        }
                    }
                }
            },
            Effect::Message(m) => msgs.push(m),
            Effect::Tutorial(m, secs, false) => msgs.tutorial(m, secs),
            Effect::Tutorial(m, secs, true) => msgs.tutorial_forced(m, secs),
            Effect::HideTutorial(m) => msgs.drop_tutorial(&m),
            Effect::Objective(n) => commands.queue(move |w: &mut World| {
                if let Some(mut q) = w.get_resource_mut::<crate::objnotify::ObjectiveQueue>() {
                    q.push(n);
                }
            }),
            Effect::TargetCard(f) => commands.queue(move |w: &mut World| {
                if let Some(mut q) = w.get_resource_mut::<crate::objnotify::ObjectiveQueue>() {
                    q.push_target(f);
                }
            }),
            Effect::Location(l, silent) => ui.location = Some((l, silent)),
            Effect::Subtitle(t, d) => ui.say(Said { text: t, left: d, total: d, by: None, radius: 0.0, main: true, priority: false }),
            Effect::Stream(name, load) => {
                // the sublevel's characters come or go
                let Some(l) = level.as_ref().and_then(|l| l.scene.levels.iter().find(|r| r.name.eq_ignore_ascii_case(&name)).cloned()) else { continue };
                // its things appear (their colliders with them) or go
                for (li, mut vis, _) in &mut instances {
                    if li.index >= l.instances.0 && li.index < l.instances.1 {
                        // (those hidden in the level itself stay so)
                        let shown = level.as_ref().and_then(|lv| lv.scene.instances.get(li.index as usize)).is_none_or(|i| i.visible);
                        *vis = if load && shown { Visibility::Inherited } else { Visibility::Hidden };
                    }
                }
                for (li, col) in &stream_cols {
                    if li.index >= l.instances.0 && li.index < l.instances.1 {
                        if load {
                            commands.entity(col.0).remove::<bevy_rapier3d::prelude::ColliderDisabled>();
                        } else {
                            commands.entity(col.0).insert(bevy_rapier3d::prelude::ColliderDisabled);
                        }
                    }
                }
                if load {
                    for s in l.spawners.0..l.spawners.1 {
                        if level.as_ref().and_then(|lv| lv.scene.spawners.get(s as usize)).is_some_and(|sp| sp.spawn_on_begin_play) {
                            spawn.write(SpawnRequest::of(s));
                        }
                    }
                } else {
                    for (e, _, from, _) in &npcs {
                        if from.0 >= l.spawners.0 && from.0 < l.spawners.1 {
                            commands.entity(e).try_despawn();
                        }
                    }
                }
            }
            Effect::Line(t, _, _, _) if t.trim().is_empty() => {}
            Effect::Line(t, d, speaker, (radius, main)) => {
                // (no speaker's name: the shipped HUD's `subtitles_mc` places only `_txt`, not
                // the `_NPC_Name_txt` its `SetSubtitles` fills)
                let by = speaker.and_then(|a| g.actors.get(a as usize)).map(|a| {
                    let npc = a.spawner.and_then(|s| npcs.iter().find(|(_, _, f, _)| f.0 == s));
                    (npc.as_ref().map(|n| n.0), npc.map(|n| n.3.translation).unwrap_or(Vec3::from(a.position)))
                });
                ui.say(Said { text: t, left: d, total: d, by, radius, main, priority: false });
            }
            Effect::FadeIn(time) => {
                if ui.alpha > 0.01 && ui.fade.map(|f| f.1 > 0.5).unwrap_or(true) {
                    ui.fade = Some((ui.alpha, 0.0, time, 0.0));
                }
            }
            Effect::Fade { to, time, color, keep } => {
                ui.fade = Some((ui.alpha, to, time.max(0.01), 0.0));
                (ui.fade_color, ui.fade_gone) = (color, !keep);
            }

            // the travel destination: a player start of this map (where a map change the
            // campaign made arrives); else, without the campaign's scripts, the map that has it
            Effect::Velocity(v, vel) => match v {
                Val::Player => {
                    if let Ok((_, mut p)) = player.single_mut() {
                        p.velocity = vel;
                        p.grounded = false;
                    }
                }
                Val::Actor(a) => vm.velocities.push((a, vel)),
                _ => {}
            },
            Effect::Place(v, pos, yaw) => match v {
                Val::Player => {
                    if let Ok((mut t, mut p)) = player.single_mut() {
                        if let Some(pos) = pos {
                            t.translation = pos + Vec3::Y * (crate::player::STAND_HALF + crate::player::RADIUS);
                            p.velocity = Vec3::ZERO;
                        }
                        if let Some(y) = yaw {
                            p.yaw = y;
                        }
                    }
                }
                _ => {
                    let Some(s) = actor(&v).and_then(|a| a.spawner) else { continue };
                    for (_, mut npc, from, mut t) in &mut npcs {
                        if from.0 == s {
                            if let Some(pos) = pos {
                                t.translation = pos;
                            }
                            if let Some(y) = yaw {
                                npc.yaw = y;
                            }
                        }
                    }
                }
            },
            Effect::StartMap(map) => {
                // (a story's end, its credits over: its whole-game package started, which is
                // its own front end: the main menu)
                if vm.story_end && map.to_ascii_lowercase().contains("gamefull") {
                    info!("level scripts: the story is over, to the main menu");
                    // (a story pack's: back to its own front end, its last difficulty open now,
                    // `t_LastDifficultyUnlockCondition`, kept in the user's settings)
                    let pack = crate::menu::DLC_PACKS.iter().position(|p| map.eq_ignore_ascii_case(p.full));
                    commands.queue(move |w: &mut World| {
                        let menu_map = match pack {
                            Some(i) => {
                                let mut s = w.resource_mut::<crate::settings::Settings>();
                                if !s.dlc_master[i] {
                                    s.dlc_master[i] = true;
                                    s.save();
                                }
                                let m = crate::menu::DLC_PACKS[i].menu;
                                if crate::loading::cache_dir().join("maps").join(format!("{}.json", m.to_ascii_lowercase())).exists() { m } else { crate::menu::MENU_MAP }
                            }
                            None => crate::menu::MENU_MAP,
                        };
                        let mut config = w.resource_mut::<crate::Config>();
                        config.map = menu_map.into();
                        config.spawn_index = None;
                        w.resource_mut::<NextState<crate::GameState>>().set(crate::GameState::Loading);
                    });
                    continue;
                }
                // (the campaign takes Corvo on itself)
                if vm.campaign.is_none() {
                    match crate::campaign::start_in(&map, None) {
                        Some((name, start)) => {
                            info!("level scripts: on to {name}");
                            travel.write(crate::mission::TravelRequest { map: name, start });
                        }
                        None => warn!("level scripts: map {map} is not cooked"),
                    }
                }
            }
            Effect::Travel(tag) => {
                let here = level.as_ref().and_then(|l| l.scene.player_starts.iter().find(|s| s.tag.eq_ignore_ascii_case(&tag)).cloned());
                match here {
                    Some(s) => {
                        if let Ok((mut t, mut p)) = player.single_mut() {
                            let pos = Vec3::from(s.position) + Vec3::Y * 0.15;
                            if t.translation.distance(pos) > 2.0 {
                                info!("level scripts: to the travel destination {tag}");
                                t.translation = pos;
                                p.yaw = s.yaw;
                                p.velocity = Vec3::ZERO;
                            }
                        }
                    }
                    None if vm.campaign.is_some() => vm.goto_fallback = Some((tag, 1.5)),
                    None => match find_start(&tag) {
                        Some((map, start)) => {
                            info!("level scripts: travel to {map} (start {tag})");
                            travel.write(crate::mission::TravelRequest { map, start });
                        }
                        None => warn!("level scripts: travel destination {tag} not found in the cooked maps"),
                    },
                }
            }
            Effect::CleanupBodies => {
                // (the dead, not one carried)
                for (e, npc, _, _) in &npcs {
                    if npc.mode == Mode::Dead {
                        commands.entity(e).try_despawn();
                    }
                }
            }
            Effect::StoryGroup(v, group) => {
                let Some(s) = actor(&v).and_then(|a| a.spawner) else { continue };
                for (_, mut npc, from, _) in &mut npcs {
                    if from.0 == s {
                        npc.story_group = group.clone();
                    }
                }
            }
            Effect::AttrMod(attr, v) => {
                // (no falling damage: `Attribute_FallingDamageModPercent` at -100)
                if attr == "Attribute_FallingDamageModPercent" {
                    stats.fall_damage_off = v.is_some_and(|v| v <= -100.0);
                }
            }
            Effect::DarkVision(secs) => commands.queue(move |w: &mut World| {
                if let Some(mut p) = w.get_resource_mut::<crate::powers::Powers>() {
                    p.dark_vision = secs.is_some();
                    p.dark_vision_left = secs.unwrap_or(0.0);
                }
            }),
        }
    }
}

/// The cooked map that has a player start tagged `tag`.
/// `DisConv_CompareDarknessLevel`'s output for the chaos level against `than`: 0 the same,
/// 1 lower, 2 higher (as roshan's r614/blink research decoded it).
/// The output a random or in-turn branch takes, and the state it leaves (`DisConvGlobalMan`'s
/// rules): the random pick by its weights, not the last again where another is near as likely;
/// the turn staying on its last output unless looping; a shuffled turn "Depleted" past its end,
/// shuffled anew as it starts over outside a running conversation (`in_conv`).
pub(crate) fn pick_turn(b: &dhcook::format::KBranch, st: &mut BranchState, in_conv: bool) -> Option<usize> {
    use dhcook::format::KBranch;
    Some(match b {
        KBranch::Random { weights, unique } => {
            let n = weights.len();
            if n == 0 {
                return None;
            }
            let roll = rand::random::<f32>() * 100.0;
            let mut sum = 0.0;
            let mut k = (0..n)
                .find(|&i| {
                    sum += weights[i];
                    sum > roll
                })
                .unwrap_or(n - 1);
            // (the other output whose weight is nearest the one picked, the first of equals)
            if *unique && k == st.last && n >= 2 {
                let w = weights[k];
                k = (0..n).filter(|&i| i != k).min_by(|a, b| (weights[*a] - w).abs().total_cmp(&(weights[*b] - w).abs())).unwrap_or(k);
            }
            st.last = k;
            k
        }
        KBranch::Sequential { count, looping, .. } => {
            if *count == 0 {
                return None;
            }
            let next = if st.turn + 1 > *count { if *looping { 1 } else { *count } } else { st.turn + 1 };
            st.turn = next;
            next as usize - 1
        }
        KBranch::Shuffled { count, looping, .. } => {
            let n = *count as usize;
            if st.order.len() != n {
                st.order = shuffled(n);
            }
            let next = st.turn + 1;
            if next > *count && !*looping {
                n
            } else {
                let next = if next > *count { 1 } else { next };
                st.turn = next;
                let k = st.order.get(next as usize - 1).copied().unwrap_or(0);
                if !in_conv && *looping && next == *count {
                    st.order = shuffled(n);
                }
                k
            }
        }
        _ => return None,
    })
}

/// The outputs 0..n in a random order (by random keys, as the original's shuffled turn sorts
/// them).
fn shuffled(n: usize) -> Vec<usize> {
    let mut keyed: Vec<(f32, usize)> = (0..n).map(|i| (rand::random::<f32>(), i)).collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
    keyed.into_iter().map(|(_, i)| i).collect()
}

pub(crate) fn darkness_branch(level: i32, than: i32) -> usize {
    if level == than {
        0
    } else if than <= level {
        2
    } else {
        1
    }
}

pub fn find_start(tag: &str) -> Option<(String, usize)> {
    #[derive(serde::Deserialize)]
    struct Starts {
        name: String,
        player_starts: Vec<dhcook::format::PlayerStart>,
    }
    let dir = crate::loading::cache_dir().join("maps");
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Ok(d) = std::fs::read(&p) else { continue };
        let Ok(s) = serde_json::from_slice::<Starts>(&d) else { continue };
        if let Some(i) = s.player_starts.iter().position(|ps| ps.tag.eq_ignore_ascii_case(tag)) {
            return Some((s.name, i));
        }
    }
    None
}


/// How many characters a subtitle shows at once (the HUD tweak's `m_SubtitleMaxChars`).
const SUBTITLE_CHARS: usize = 156;

/// The part of a line's words shown `done` (0..1) into its voice: a long one in parts of no more
/// than `SUBTITLE_CHARS`, broken between words, each for its share of the letters
/// (`DisSubtitle.m_TextPartsRatio`; where it breaks and the shares are our reading).
fn subtitle_part(text: &str, done: f32) -> &str {
    let total = text.chars().count();
    if total <= SUBTITLE_CHARS {
        return text;
    }
    let (mut rest, mut before) = (text, 0usize);
    loop {
        let end = rest.char_indices().nth(SUBTITLE_CHARS).map(|(i, _)| i);
        let cut = end.map_or(rest.len(), |e| match rest[e..].starts_with(char::is_whitespace) {
            true => e,
            false => rest[..e].rfind(char::is_whitespace).filter(|c| *c > 0).unwrap_or(e),
        });
        let (part, after) = rest.split_at(cut);
        before += part.chars().count();
        let after_trimmed = after.trim_start();
        if after_trimmed.is_empty() || done < before as f32 / total as f32 {
            return part.trim();
        }
        before += after.chars().count() - after_trimmed.chars().count();
        rest = after_trimmed;
    }
}

/// The subtitle shown: each list's line of the greatest weight above 0 (the first of equals),
/// the main list's before the secondary's; the options' `SubtitlesMode` (0 off, 1 main
/// dialogue, 2 all).
fn choose_subtitle(said: &[Said], mode: u8, weight: impl Fn(&Said) -> f32) -> Option<String> {
    let pick = |main: bool| {
        let mut best: Option<(f32, &Said)> = None;
        for s in said.iter().filter(|s| s.main == main) {
            let w = weight(s);
            if w > 0.0 && best.is_none_or(|b| w > b.0) {
                best = Some((w, s));
            }
        }
        best.map(|b| subtitle_part(&b.1.text, if b.1.total > 0.0 { 1.0 - b.1.left / b.1.total } else { 0.0 }).to_string())
    };
    match mode {
        0 => None,
        1 => pick(true),
        _ => pick(true).or_else(|| pick(false)),
    }
}

/// `Strong.easeOut` over 0..1.
fn ease_out5(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(5)
}

fn update_ui(
    time: Res<Time>,
    vm: Res<Vm>,
    mut ui: ResMut<ScriptUi>,
    mut barks: MessageReader<crate::barks::Subtitle>,
    cinematic_fade: Res<crate::matinee::CinematicFade>,
    settings: Res<crate::settings::Settings>,
    mut objectives: Query<(&mut Text, &mut TextColor), With<ObjectivesText>>,
    mut fade: Query<&mut BackgroundColor, With<FadeOverlay>>,
    mut subtitle: Query<(&mut Text, &mut TextColor), (With<SubtitleText>, Without<ObjectivesText>)>,
    (npcs, player): (Query<(&Npc, &Transform), Without<Player>>, Query<&Transform, With<Player>>),
    dominant: Option<Res<crate::audio::DominantSpeaker>>,
) {
    let dt = time.delta_secs();
    for b in barks.read() {
        if b.priority && b.text.is_empty() {
            ui.said.retain(|s| !s.priority);
            continue;
        }
        ui.say(Said { text: b.text.clone(), left: b.secs, total: b.secs, by: b.by.map(|e| (Some(e), Vec3::ZERO)), radius: b.radius, main: b.main, priority: b.priority });
    }
    // (as roshan's r614/blink research read the conversation manager's tick) a line goes
    // when its voice stops or its speaker falls; of those left, each list shows the one whose
    // speaker is nearest for its voice radius (`1 - distance / radius`, none beyond it), the
    // main list's before the secondary's (the barks', left out by `SubtitlesMode_Dialogs`)
    ui.said.retain_mut(|s| {
        s.left -= dt;
        s.left > 0.0 && s.by.and_then(|b| b.0).is_none_or(|e| npcs.get(e).is_ok_and(|(n, _)| !n.is_down()))
    });
    let ear = player.single().ok().map(|t| t.translation);
    let dominant = dominant.and_then(|d| d.0);
    let weight = |s: &Said| -> f32 {
        // (an audiograph's words; the dominant line's speaker's, the dominant hook's 99)
        if s.priority || dominant.is_some_and(|d| s.by.and_then(|b| b.0) == Some(d)) {
            return 99.0;
        }
        match (s.by, ear) {
            (Some((e, at)), Some(ear)) => {
                let at = e.and_then(|e| npcs.get(e).ok()).map_or(at, |(_, t)| t.translation);
                1.0 - at.distance(ear) / s.radius.max(0.01)
            }
            _ => 1.0,
        }
    };
    let line = choose_subtitle(&ui.said, settings.subtitle_mode, weight);
    // the field: a line set opens it, none closes it and clears it once faded
    let field = &mut ui.sub_field;
    match line {
        Some(l) => {
            if field.0 != l || field.2 < 1.0 {
                let at = field.1 + (field.2 - field.1) * ease_out5(field.3 / SUB_FADE);
                *field = (l, at, 1.0, 0.0);
            }
        }
        None if field.2 > 0.0 => {
            let at = field.1 + (field.2 - field.1) * ease_out5(field.3 / SUB_FADE);
            *field = (field.0.clone(), at, 0.0, 0.0);
        }
        None => {}
    }
    field.3 += dt;
    let alpha = field.1 + (field.2 - field.1) * ease_out5(field.3 / SUB_FADE);
    if field.2 <= 0.0 && field.3 >= SUB_FADE {
        field.0.clear();
    }
    if let Ok((mut t, mut c)) = subtitle.single_mut() {
        if t.0 != field.0 {
            t.0 = field.0.clone();
        }
        if (c.0.alpha() - alpha).abs() > 1e-3 {
            c.0.set_alpha(alpha);
        }
    }
    if vm.is_changed() {
        if let Ok((mut t, mut c)) = objectives.single_mut() {
            let mut s = String::new();
            for path in &vm.objectives {
                let Some(o) = vm.g.objectives.iter().find(|o| o.path == *path) else { continue };
                let done = vm.tasks.get(path).map(|t| t.0 == TaskState::Completed).unwrap_or(false);
                if done {
                    continue;
                }
                s.push_str(&o.text);
                s.push('\n');
                for task in &o.tasks {
                    if let Some((state, hidden)) = vm.tasks.get(&task.path) {
                        if !hidden && *state == TaskState::Active {
                            s.push_str("   ");
                            s.push_str(&task.text);
                            s.push('\n');
                        }
                    }
                }
            }
            if t.0 != s {
                t.0 = s;
                ui.objectives_age = 0.0;
            }
            // (the original shows changes as they happen, `objnotify`, and keeps the list in the
            // journal; `DH_OBJECTIVES=1` keeps it up here)
            ui.objectives_age += dt;
            let a = if std::env::var("DH_OBJECTIVES").is_ok() { 1.0 } else { 0.0 };
            let want = c.0.with_alpha(0.9 * a);
            if c.0 != want {
                c.0 = want;
            }
        }
    }
    if let Some(a) = cinematic_fade.0 {
        ui.alpha = a;
        ui.black = 0.0;
    } else if let Some((from, to, len, el)) = &mut ui.fade {
        *el += dt;
        let k = (*el / *len).min(1.0);
        let a = *from + (*to - *from) * k;
        let finished = k >= 1.0;
        let to_v = *to;
        ui.alpha = a;
        if finished {
            ui.fade = None;
            ui.alpha = if ui.fade_gone { 0.0 } else { to_v };
        }
    }
    // never leave the player blind for long (fade-ins we can't reproduce)
    if ui.alpha > 0.99 && ui.fade.is_none() {
        ui.black += dt;
        if ui.black > 8.0 {
            ui.fade = Some((1.0, 0.0, 1.0, 0.0));
        }
    } else {
        ui.black = 0.0;
    }
    if let Ok(mut bg) = fade.single_mut() {
        // (the scenes' own fades are black)
        let [r, g, b] = if cinematic_fade.0.is_some() || cinematic_fade.1 > ui.alpha { [0.0; 3] } else { ui.fade_color };
    let shown = ui.alpha.max(cinematic_fade.1);
        let want = Color::srgba(r, g, b, shown.clamp(0.0, 1.0));
        if bg.0 != want {
            bg.0 = want;
        }
    }
}
