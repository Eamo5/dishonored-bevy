//! Matinee playback: the level scripts' `SeqAct_Interp` sequences (cooked into
//! `kismet.matinees`) move actors along their keyframed paths, show / hide and switch them,
//! cut between cameras and fade the screen. The VM keeps each matinee's clock and fires its
//! event and sound keys; this module applies the tracks to the world every frame.

use crate::arms::ArmsRoot;
use crate::combat::ViewModel;
use crate::kismet::Vm;
use crate::level::{InstanceCollider, LevelInstance, LevelLight};
use crate::particles::ParticleEmitter;
use crate::player::{Player, PlayerCamera};
use crate::GameState;
use bevy::prelude::*;
use dhcook::format::{KActor, KCurvePoint, KMatinee, KTrack};
use dhcook::xform::{ue_dir, ue_point};
use std::collections::{HashMap, HashSet};

pub struct MatineePlugin;

impl Plugin for MatineePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MatineeState>()
            .init_resource::<CinematicFade>()
            .init_resource::<SceneArms>()
            .add_systems(OnEnter(GameState::InGame), reset)
            // (skipping: held, `skip`)
            .add_systems(Update, (play_matinees, settle_released_player, ride_platforms).chain().after(crate::save::restore_npcs).run_if(in_state(GameState::InGame)))
            .add_systems(PostUpdate, cinematic_camera.before(TransformSystems::Propagate).run_if(in_state(GameState::InGame)));
    }
}

/// Corvo's arms in a scene (the player group's animation keys: holding the dying Empress):
/// the sequence, the time into it, looping, rate, and the key (matinee, index).
#[derive(Resource, Default)]
pub struct SceneArms(pub Option<(String, f32, bool, f32, (u32, usize))>);

impl SceneArms {
    /// The key playing on Corvo's rig, if it is: a key past its sequence's end (not looping)
    /// plays nothing, as the stretched key reports none there (0x00905740): he is himself again
    /// for the rest of the scene. (Held on its last frame, the letter's bow had kept his view at
    /// the Empress's waist through the scenes after it.)
    pub fn playing(&self, lib: &crate::anim::CharAnims) -> Option<&(String, f32, bool, f32, (u32, usize))> {
        self.0.as_ref().filter(|s| lib.find(&s.0).is_some_and(|c| s.2 || s.1 <= lib.duration(c) + 0.05))
    }
}

/// Screen fade set by a matinee's director (0 clear .. 1 black), overriding script fades; and the
/// black a skipped scene goes through (`skip.rs`), over either.
#[derive(Resource, Default)]
pub struct CinematicFade(pub Option<f32>, pub f32);

#[derive(Resource, Default)]
pub struct MatineeState {
    /// characters walking in a scene, and those a scene moves; those looking at something
    npc_walk: HashSet<Entity>,
    /// scenes held at a place for one of their characters still walking to its mark
    /// (`WaitForGoalReached`), by their ops; how long each has been held for each key
    pub holds: HashMap<u32, f32>,
    held_for: HashMap<(u32, u32, usize), f32>,
    lookers: HashSet<Entity>,
    scene_npcs: HashSet<Entity>,
    /// actors' initial placement (UE space), for tracks relative to it
    initial: HashMap<u32, Mat4>,
    /// render / collider entities' transforms before any matinee moved them
    base: HashMap<Entity, Transform>,
    /// instance index -> (render entity, collider entity)
    by_instance: HashMap<u32, (Entity, Option<Entity>)>,
    /// the director's camera: world transform and vertical field of view (degrees)
    pub camera: Option<(Transform, f32)>,
    /// the player's camera before the cut-scene took it
    saved: Option<(Transform, f32)>,
    /// colliders moved this frame: (entity, before, after)
    platforms: Vec<(Entity, Transform, Transform)>,
    /// props a scene animates: the key each one plays (matinee, key index)
    prop_keys: HashMap<Entity, (u32, usize)>,
    /// NPCs a scene animates: the key each one plays (matinee, key index)
    npc_keys: HashMap<Entity, (u32, usize)>,
    /// and how far their clips' roots have walked them
    walks: HashMap<Entity, RootWalk>,
    /// (matinee, clip) a character was keyed but lacks (logged once)
    missing: HashSet<(u32, String)>,
    /// (matinee op, NPC) already put on their stage mark
    staged: HashSet<(u32, Entity)>,
    /// the player carried by a scene: where the ride began, and the scene (op)
    player_base: Option<Transform>,
    player_ride: Option<u32>,
    /// carried characters: where they were when the ride began
    ride_base: HashMap<Entity, Transform>,
    /// the player put on his group's stage mark (`InterpGroupPlayer.m_StageMarkGroup`): the
    /// scene (op), from where and facing what (position, yaw, pitch), to where (position, yaw),
    /// and how far through the blend
    player_stage: Option<(u32, Vec3, f32, f32, Vec3, f32, f32)>,
    /// the scenes that have put him on their marks (the latest started takes him)
    player_staged: HashSet<u32>,
    /// held by a scene of his group (`StatePlayerMasterSoiree`: movement disabled)
    player_held: bool,
    /// that scene let him go this frame (to stand him where it left his eye)
    player_released: bool,
    /// how far he may look in the scene that has him (`DisInterpTrackAllowPlayerLook`)
    pub look: Option<SceneLook>,
    /// the way he faced as each scene (op) with no mark to face him began
    look_from: HashMap<u32, f32>,
    /// the heading of what carries him, last frame: he turns with it
    ride_yaw: Option<f32>,
    /// material parameters the scenes' tracks set (material instance, parameter, value, whether a
    /// colour), and the value last set by each track (matinee, group, track)
    pub mat_params: Vec<(String, String, [f32; 3], bool)>,
    mat_last: HashMap<(u32, usize, usize), [f32; 3]>,
    /// the characters whose hands a scene fills, and the shots fired (op, group, key)
    hands: HashSet<Entity>,
    fired: HashSet<(u32, usize, usize)>,
    /// how many of a toggle track's keys have passed (op, group, track, actor)
    toggled: HashMap<(u32, u32, u32, u32), usize>,
    /// what playing scenes switch off as they end (op, actor)
    ends_off: HashSet<(u32, u32)>,
    /// where the actors of a scene that goes on from where they are (`bNoResetOnRewind`) stood
    /// as it began (op, actor; UE space)
    begun: HashMap<(u32, u32), Mat4>,
}

/// Corvo's look in a scene: the way it faces him, and how far from it he may turn and look up
/// and down (radians, the engine's: least and most yaw, then pitch).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneLook {
    pub yaw: f32,
    pub limits: [f32; 4],
}

impl SceneLook {
    /// Eased back within the limits at this rate (rad/s) where he starts outside them.
    const EASE: f32 = 2.5;

    /// From a key's degrees (yaw to the right, UE's way).
    fn new(yaw: f32, d: [f32; 4]) -> Self {
        SceneLook { yaw, limits: [-d[1], -d[0], d[2], d[3]].map(f32::to_radians) }
    }

    /// The look (yaw, pitch) he comes to, from what it was before his input and what that made
    /// of it: kept within the limits; outside them it comes back of itself, his input waiting.
    pub fn held(&self, before: (f32, f32), now: (f32, f32), dt: f32) -> (f32, f32) {
        let wrap = |a: f32| (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        let keep = |before: f32, now: f32, lo: f32, hi: f32| {
            if before >= lo - 1e-3 && before <= hi + 1e-3 {
                now.clamp(lo, hi)
            } else {
                before + (before.clamp(lo, hi) - before).clamp(-Self::EASE * dt, Self::EASE * dt)
            }
        };
        let [ylo, yhi, plo, phi] = self.limits;
        (self.yaw + keep(wrap(before.0 - self.yaw), wrap(now.0 - self.yaw), ylo, yhi), keep(before.1, now.1, plo, phi))
    }
}

#[cfg(test)]
mod look_tests {
    use super::*;

    /// A clip whose root steps up and turns about (`Empty_Distraction_Railing_Back_In`) takes its
    /// character there, whole though its next key comes before its last frame was played.
    #[test]
    fn a_scenes_clip_walks_its_character_by_its_root() {
        use dhcook::format::{AnimClip, AnimFile, BoneDef, KeyTrack, SkeletonDef};
        let clip = |name: &str, x: f32, turn: f32| AnimClip {
            name: name.into(),
            duration: 1.0,
            rate: 30.0,
            frames: 31,
            root_translation: KeyTrack { bone: 0, frames: vec![0, 30], values: vec![[0.0, -0.9, 0.0], [x, -0.9, 0.0]] },
            root_rotation: KeyTrack { bone: 0, frames: vec![0, 15, 30], values: [0.0, turn * 0.5, turn].map(|a| Quat::from_rotation_y(a).to_array()).to_vec() },
            ..Default::default()
        };
        let skeleton = SkeletonDef { bones: vec![BoneDef { name: "root0_jnt".into(), parent: -1, rotation: [0.0, 0.0, 0.0, 1.0], translation: [0.0; 3] }], ..Default::default() };
        let lib = crate::anim::CharAnims::new(&skeleton, vec![std::sync::Arc::new(AnimFile { bones: vec!["root0_jnt".into()], clips: vec![clip("In", 0.6, std::f32::consts::PI), clip("Loop", 0.0, 0.0), clip("Out", 0.5, 0.0)] })]);
        let key = |t: f32, n: &str| (t, n.to_string(), 0.0, 1.0, false);
        let group = dhcook::format::KInterpGroup { tracks: vec![KTrack::Anim(vec![key(0.0, "In"), key(1.0, "Loop"), key(2.0, "Out")]), KTrack::AnimRoot(vec![1, 0, 1])], ..Default::default() };
        let (mut walk, mut at, mut yaw) = (RootWalk::default(), Vec3::ZERO, 0.0f32);
        for i in 0..90 {
            let (go, turn) = walk.step(&group, i as f32 * 0.035, &lib, yaw);
            at += go;
            yaw += turn;
            if i == 40 {
                // (up to the rail, 0.6 m ahead, and about)
                assert!((at - Vec3::new(0.0, 0.0, -0.6)).length() < 1e-3 && (yaw - std::f32::consts::PI).abs() < 1e-3, "{at} {yaw}");
            }
        }
        // (then half a metre off it, the way he now faces)
        assert!((at - Vec3::new(0.0, 0.0, -0.1)).length() < 1e-3, "{at}");
    }

    /// A scene's tracks each show as their weights have them, in their order: a posture coming
    /// up, a gesture over it once it is there, and neither past its going down.
    #[test]
    fn a_scenes_tracks_show_by_their_weights() {
        let key = |t: f32, v: f32| KCurvePoint { t, v: [v, 0.0, 0.0], ..Default::default() };
        let anim = |t: f32, name: &str| KTrack::Anim(vec![(t, name.into(), 0.0, 1.0, false)]);
        let group = dhcook::format::KInterpGroup {
            tracks: vec![
                anim(1.0, "Posture_IdleLeft"),
                KTrack::AnimWeight(vec![key(1.0, 0.0), key(1.5, 1.0), key(9.0, 1.0), key(9.5, 0.0)]),
                KTrack::Sound(vec![]),
                anim(0.0, "Gesture_Smoke"),
                KTrack::AnimWeight(vec![key(0.0, 0.0), key(3.0, 0.0), key(4.0, 1.0), key(8.0, 1.0), key(9.0, 0.0)]),
                anim(6.0, "Gesture_Flick"),
            ],
            ..Default::default()
        };
        let on = |t: f32| playing(&group, t).iter().map(|p| (p.key.1.clone(), (p.weight * 100.0).round() as i32, p.rising)).collect::<Vec<_>>();
        assert!(on(0.5).is_empty());
        assert_eq!(on(1.25), [("Posture_IdleLeft".to_string(), 50, true)]);
        assert_eq!(on(3.5), [("Posture_IdleLeft".to_string(), 100, false), ("Gesture_Smoke".to_string(), 50, true)]);
        // (a track with no weight of its own shows whole from its first key)
        assert_eq!(on(6.0).last().unwrap(), &("Gesture_Flick".to_string(), 100, false));
        assert_eq!(on(10.0), [("Gesture_Flick".to_string(), 100, false)]);
    }

    /// Within a scene's limits the look is his; at their edge it stops, and from outside them it
    /// comes back whatever he does.
    #[test]
    fn a_scene_keeps_the_look_within_its_limits() {
        // (20 degrees left, 40 right, 10 down, 30 up, about a heading of 3 rad)
        let l = SceneLook::new(3.0, [-20.0, 40.0, -10.0, 30.0]);
        let deg = |d: f32| d.to_radians();
        let (y, p) = l.held((3.0, 0.0), (3.0 + deg(15.0), deg(5.0)), 0.016);
        assert!((y - 3.0 - deg(15.0)).abs() < 1e-4 && (p - deg(5.0)).abs() < 1e-4);
        // (to the left is the engine's positive yaw)
        assert!((l.held((3.0, 0.0), (3.0 + deg(90.0), 0.0), 0.016).0 - 3.0 - deg(20.0)).abs() < 1e-4);
        assert!((l.held((3.0, 0.0), (3.0 - deg(90.0), 0.0), 0.016).0 - 3.0 + deg(40.0)).abs() < 1e-4);
        assert!((l.held((3.0, 0.0), (3.0, deg(-60.0)), 0.016).1 - deg(-10.0)).abs() < 1e-4);
        // (begun looking away: eased back, his input waiting)
        let (y, _) = l.held((3.0 + deg(80.0), 0.0), (3.0 + deg(100.0), 0.0), 0.1);
        assert!((y - 3.0 - deg(80.0) + 0.25).abs() < 1e-4);
        // (locked: no look of his own)
        assert_eq!(SceneLook::new(1.0, [0.0; 4]).held((1.0, 0.0), (1.3, 0.2), 0.016), (1.0, 0.0));
    }
}

impl MatineeState {
    fn record_platform_motion(&mut self, entity: Entity, before: Transform, after: Transform) {
        if let Some(motion) = self.platforms.iter_mut().find(|m| m.0 == entity) {
            motion.2 = after;
        } else {
            self.platforms.push((entity, before, after));
        }
    }
    pub fn saved_player_ride(&self) -> Option<(u32, [f32; 16])> {
        Some((self.player_ride?, self.player_base?.to_matrix().to_cols_array()))
    }

    pub fn restore_player_ride(&mut self, saved: Option<(u32, [f32; 16])>) {
        self.player_ride = saved.map(|(op, _)| op);
        self.player_base = saved.map(|(_, base)| Transform::from_matrix(Mat4::from_cols_array(&base)));
    }

    pub fn saved_ride_base(&self, entity: Entity) -> Option<[f32; 16]> {
        self.ride_base.get(&entity).map(|t| t.to_matrix().to_cols_array())
    }

    pub fn restore_ride_base(&mut self, entity: Entity, base: [f32; 16]) {
        self.ride_base.insert(entity, Transform::from_matrix(Mat4::from_cols_array(&base)));
    }

    /// A mover's place before any matinee moved it (taken as it is now if not known yet): a
    /// save puts movers back where their matinees left them, relative to it.
    pub fn base_of(&mut self, e: Entity, now: Transform) -> Transform {
        *self.base.entry(e).or_insert(now)
    }
}

fn reset(mut st: ResMut<MatineeState>, mut fade: ResMut<CinematicFade>) {
    *st = MatineeState::default();
    *fade = CinematicFade::default();
}

#[cfg(test)]
mod ride_save_tests {
    use super::*;

    #[test]
    fn platform_motion_uses_frame_endpoints_not_intermediate_attachment_updates() {
        let entity = Entity::PLACEHOLDER;
        let mut state = MatineeState::default();
        let start = Transform::from_xyz(2.0, 0.0, 3.0);
        let intermediate = Transform::from_rotation(Quat::from_rotation_y(1.57));
        let end = Transform::from_xyz(2.1, 0.0, 3.0);
        state.record_platform_motion(entity, start, intermediate);
        state.record_platform_motion(entity, intermediate, end);
        assert_eq!(state.platforms.len(), 1);
        let (_, before, after) = state.platforms[0];
        let delta = after.to_matrix() * before.to_matrix().inverse();
        assert!(delta.abs_diff_eq(Mat4::from_translation(Vec3::X * 0.1), 1e-5));
    }

    #[test]
    fn player_ride_round_trip_retains_initial_placement_and_clears_stale_state() {
        let initial = Transform::from_xyz(12.0, 2.0, -7.0)
            .with_rotation(Quat::from_rotation_y(0.4));
        let mut original = MatineeState::default();
        original.player_ride = Some(42);
        original.player_base = Some(initial);
        let encoded = serde_json::to_string(&original.saved_player_ride()).unwrap();
        let mut restored = MatineeState::default();
        restored.restore_player_ride(serde_json::from_str(&encoded).unwrap());
        assert_eq!(restored.player_ride, Some(42));
        // On a ride without a stage mark, the restored current transform must
        // never replace the original base, otherwise movement gets applied twice.
        let delta = Mat4::from_translation(Vec3::new(4.0, 0.0, 3.0));
        let current = Transform::from_matrix(delta * initial.to_matrix());
        let base = restored.player_base.get_or_insert(current);
        assert!((delta * base.to_matrix()).abs_diff_eq(current.to_matrix(), 1e-5));
        restored.restore_player_ride(None);
        assert!(restored.player_base.is_none());
        assert!(restored.player_ride.is_none());
    }

    #[test]
    fn restored_passenger_base_does_not_apply_vehicle_motion_twice() {
        let mut world = World::new();
        let old = world.spawn_empty().id();
        let new = world.spawn_empty().id();
        let base = Transform::from_xyz(-89.0, -20.0, 65.0)
            .with_rotation(Quat::from_rotation_y(0.3));
        let delta = Transform::from_xyz(2.0, 0.0, -12.0)
            .with_rotation(Quat::from_rotation_y(-0.2)).to_matrix();
        let saved_position = Transform::from_matrix(delta * base.to_matrix());
        let mut original = MatineeState::default();
        original.ride_base.insert(old, base);
        let data = original.saved_ride_base(old).unwrap();
        let mut restored = MatineeState::default();
        restored.restore_ride_base(new, data);
        let initial = *restored.ride_base.entry(new).or_insert(saved_position);
        let resumed = delta * initial.to_matrix();
        assert!(resumed.abs_diff_eq(saved_position.to_matrix(), 1e-5));
        assert!(!(delta * saved_position.to_matrix()).abs_diff_eq(resumed, 0.01));
        assert!(restored.saved_ride_base(old).is_none());
    }
}

/// UE3 FRotationMatrix (column vectors, UE space).
fn rot_matrix(r: [i32; 3]) -> Mat4 {
    let k = std::f32::consts::TAU / 65536.0;
    let (sp, cp) = (r[0] as f32 * k).sin_cos();
    let (sy, cy) = (r[1] as f32 * k).sin_cos();
    let (sr, cr) = (r[2] as f32 * k).sin_cos();
    Mat4::from_cols(
        Vec4::new(cp * cy, cp * sy, sp, 0.0),
        Vec4::new(sr * sp * cy - cr * sy, sr * sp * sy + cr * cy, -sr * cp, 0.0),
        Vec4::new(-(cr * sp * cy + sr * sy), cy * sr - cr * sp * sy, cr * cp, 0.0),
        Vec4::W,
    )
}

/// A UE-space matrix in Bevy space (swap Y/Z, centimetres to metres).
fn ue_to_bevy(m: Mat4) -> Mat4 {
    let swap = Mat4::from_cols(Vec4::X, Vec4::Z, Vec4::Y, Vec4::W);
    Mat4::from_scale(Vec3::splat(0.01)) * swap * m * swap * Mat4::from_scale(Vec3::splat(100.0))
}

/// A Bevy-space matrix in UE space (the inverse of `ue_to_bevy`).
fn bevy_to_ue(m: Mat4) -> Mat4 {
    let swap = Mat4::from_cols(Vec4::X, Vec4::Z, Vec4::Y, Vec4::W);
    Mat4::from_scale(Vec3::splat(100.0)) * swap * m * swap * Mat4::from_scale(Vec3::splat(0.01))
}

fn cubic(p0: f32, t0: f32, p1: f32, t1: f32, a: f32) -> f32 {
    let a2 = a * a;
    let a3 = a2 * a;
    (2.0 * a3 - 3.0 * a2 + 1.0) * p0 + (a3 - 2.0 * a2 + a) * t0 + (a3 - a2) * t1 + (-2.0 * a3 + 3.0 * a2) * p1
}

/// UE3 FInterpCurve evaluation (linear, constant or Hermite segments).
fn eval(points: &[KCurvePoint], t: f32) -> Option<[f32; 3]> {
    let first = points.first()?;
    if points.len() == 1 || t <= first.t {
        return Some(first.v);
    }
    let last = points.last()?;
    if t >= last.t {
        return Some(last.v);
    }
    let i = points.windows(2).position(|w| t >= w[0].t && t < w[1].t)?;
    let (a, b) = (&points[i], &points[i + 1]);
    let d = (b.t - a.t).max(1e-6);
    let k = (t - a.t) / d;
    Some(match a.mode {
        2 => a.v,
        0 => [0, 1, 2].map(|c| a.v[c] + (b.v[c] - a.v[c]) * k),
        _ => [0, 1, 2].map(|c| cubic(a.v[c], a.leave[c] * d, b.v[c], b.arrive[c] * d, k)),
    })
}

/// The latest key at or before `t` of a stepped track.
fn latest<T: Copy>(keys: &[(f32, T)], t: f32) -> Option<T> {
    keys.iter().filter(|k| k.0 <= t + 1e-4).last().map(|k| k.1)
}

fn actor_tm(a: &KActor) -> Mat4 {
    Mat4::from_translation(Vec3::from(a.ue_location)) * rot_matrix(a.rotation)
}

/// A UE-space actor transform evaluated from a move track.
fn move_tm(pos: &[KCurvePoint], rot: &[KCurvePoint], relative: bool, init: Mat4, t: f32) -> Mat4 {
    let key = |t: f32| {
        let p = eval(pos, t).map(Vec3::from).unwrap_or(Vec3::ZERO);
        // Euler track: X roll, Y pitch, Z yaw, in degrees
        let e = eval(rot, t).unwrap_or([0.0; 3]);
        let k = 65536.0 / 360.0;
        Mat4::from_translation(p) * rot_matrix([(e[1] * k) as i32, (e[2] * k) as i32, (e[0] * k) as i32])
    };
    // (a track the cook marks relative whose keys are world places, its first beside the actor:
    // `MoveFrame` left at its default, `IMF_World`, isn't stored, and the cook read its absence as
    // relative. Taken as relative, a track whose actor stands off its first key was turned about
    // that offset: Kingsparrow's boat, placed 3 m and 18 degrees from its first key, the same keys
    // in both chaos versions with the boat placed differently in each, ran 20 m off its course
    // into the island's rocks. Our reading: those with the first key within 8 m of the actor
    // follow their keys; those further, as the Tower's boat lowered from its dock, are relative)
    let first = key(f32::MIN);
    let (p0, i0) = (first.w_axis.truncate(), init.w_axis.truncate());
    let world_keys = p0.length() > 100.0 && p0.distance(i0) < 800.0;
    if relative && !world_keys {
        // relative to where the actor stood when it began: the first key is that place (the
        // Tower's boat is lowered from the dock, sails, and rises in the waterlock)
        init * first.inverse() * key(t)
    } else {
        key(t)
    }
}

/// A Bevy camera transform from a UE actor matrix (UE cameras look down +X, up +Z).
fn camera_transform(m: Mat4) -> Transform {
    let pos = Vec3::from(ue_point(m.w_axis.truncate().to_array()));
    let fwd = Vec3::from(ue_dir(m.x_axis.truncate().to_array())).normalize_or(Vec3::NEG_Z);
    let up = Vec3::from(ue_dir(m.z_axis.truncate().to_array())).normalize_or(Vec3::Y);
    Transform::from_translation(pos).looking_to(fwd, up)
}

/// A key of a scene's animation track: start, sequence, start offset, rate, looping.
type AnimKey = (f32, String, f32, f32, bool);

/// An animation track of a group's playing into its scene.
struct Playing<'a> {
    /// track and key (`track * 10_000 + key`)
    id: usize,
    key: &'a AnimKey,
    laid: Option<&'a dhcook::format::KStretch>,
    /// where its sequence is, at what pace, whether looping
    at: (f32, f32, bool),
    /// how much of it shows over what lies beneath
    weight: f32,
    /// it came up to that rather than starting so
    rising: bool,
    /// its root bone's moving moves the character (`m_MatineeRootMotionMode`), not the mesh
    walks: bool,
}

/// What a group's animation tracks play `t` into their scene, in the tracks' order: each with
/// its weight (`KTrack::AnimWeight`; all of it without one), none that shows nothing or whose
/// laid out key is past its end.
fn playing(group: &dhcook::format::KInterpGroup, t: f32) -> Vec<Playing<'_>> {
    let mut out = Vec::new();
    for (i, tr) in group.tracks.iter().enumerate() {
        let KTrack::Anim(keys) = tr else { continue };
        let (mut stretch, mut curve, mut modes) = (None, None, None);
        for tr in &group.tracks[i + 1..] {
            match tr {
                KTrack::AnimStretch(s) if s.len() == keys.len() => stretch = Some(s),
                KTrack::AnimWeight(p) => curve = Some(p),
                KTrack::AnimRoot(m) => modes = Some(m),
                _ => break,
            }
        }
        let weight = |t: f32| curve.and_then(|p| eval(p, t)).map_or(1.0, |v| v[0].clamp(0.0, 1.0));
        let Some(k) = keys.iter().rposition(|k| k.0 <= t + 1e-4) else { continue };
        let laid = stretch.and_then(|s| s[k].as_ref());
        let Some(at) = key_time(&keys[k], laid, t) else { continue };
        let w = weight(t);
        if w > 1e-3 {
            out.push(Playing { id: i * 10_000 + k, key: &keys[k], laid, at, weight: w, rising: weight(t - 0.1) < WHOLE, walks: modes.is_some_and(|m| m.get(k).is_some_and(|m| *m > 0)) });
        }
    }
    out
}

/// A clip with this much weight hides what lies beneath it.
const WHOLE: f32 = 0.999;

/// `play_group`'s key for a character standing by itself beneath its scene's clips.
const STANDING: usize = usize::MAX;

/// A character's pose `t` into its scene, as the original's `MatineeStackNode` makes it: its
/// group's tracks in their order, each over those before it as strongly as its weight has it and
/// on the joints its clip keys, and beneath them all the character standing (`idle`). The
/// topmost whole-body clip that hides the rest is its animator's own clip, those above it are
/// stacked on it. `was`: the key it had for its own (none: not yet the scene's); returns the key
/// now, or none if its sets have none of the clips.
pub(crate) fn play_group(group: &dhcook::format::KInterpGroup, t: f32, animator: &mut crate::anim::Animator, was: Option<usize>, idle: Option<crate::anim::ClipId>) -> Option<usize> {
    let lib = animator.lib.clone();
    // (a clip played through holds its last frame, as a track's key does past its end)
    let time = |clip, (s, _, looping): (f32, f32, bool)| {
        let len = lib.duration(clip).max(1e-3);
        if looping { s.rem_euclid(len) } else { s.min(len) }
    };
    let on: Vec<(Playing, crate::anim::ClipId)> = playing(group, t).into_iter().filter_map(|p| lib.find(&p.key.1).map(|c| (p, c))).collect();
    let base = on.iter().rposition(|(p, c)| p.weight >= WHOLE && !lib.partial(*c));
    animator.stack = on[base.map_or(0, |b| b + 1)..].iter().map(|(p, c)| crate::anim::Stacked { clip: *c, t: time(*c, p.at), weight: p.weight, rooted: !p.walks }).collect();
    if let Some((p, clip)) = base.map(|b| &on[b]) {
        let (s, pace, looping) = p.at;
        if was != Some(p.id) {
            animator.restart(*clip, looping, pace, if p.rising { 0.0 } else { 0.2 });
            animator.seek(s);
            animator.root_shown(!p.walks);
        } else if p.laid.is_some() {
            // (stretched: kept to the key's place along its sequence, a loop starting over, a
            // stretch at its pace)
            animator.play(*clip, false, pace, 0.2);
            if animator.current().is_some_and(|c| (c.t - s).abs() > 0.08) {
                animator.seek(s);
            }
        }
        return Some(p.id);
    }
    // nothing of its whole body: standing, beneath whatever plays on parts of it
    let covered = on.iter().any(|(p, c)| p.weight > 0.5 && !lib.partial(*c));
    match idle {
        Some(idle) if !on.is_empty() || weighted(group) => {
            if was != Some(STANDING) {
                animator.play(idle, true, 1.0, if covered { 0.0 } else { 0.25 });
            }
            Some(STANDING)
        }
        // past a laid out key's end: its last frame held, the character still the scene's
        _ => {
            let last = group
                .tracks
                .iter()
                .enumerate()
                .filter_map(|(i, tr)| if let KTrack::Anim(keys) = tr { keys.iter().rposition(|k| k.0 <= t + 1e-4).map(|k| (i * 10_000 + k, &keys[k])) } else { None })
                .filter(|(_, k)| !k.1.to_ascii_lowercase().ends_with("_face"))
                .max_by(|a, b| a.1 .0.total_cmp(&b.1 .0))?;
            let clip = lib.find(&last.1 .1)?;
            if was != Some(last.0) {
                animator.restart(clip, false, 0.0, 0.2);
                animator.seek(lib.duration(clip));
            } else {
                animator.play(clip, false, 0.0, 0.2);
            }
            Some(last.0)
        }
    }
}

/// A scene's clips moving their character by their root bones (`MRMM_Translate`): the key that
/// does, how it faced as that began, and where the root was last (`CharAnims::root_at`).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RootWalk {
    key: Option<usize>,
    yaw: f32,
    at: (Vec3, f32),
}

impl RootWalk {
    /// How far the character goes and turns now, `t` into its scene, facing `yaw`: up to the
    /// railing he leans on, to the wall, round and back against it. (A key's last step is taken as
    /// the next takes over; one started over takes none.)
    pub fn step(&mut self, group: &dhcook::format::KInterpGroup, t: f32, lib: &crate::anim::CharAnims, yaw: f32) -> (Vec3, f32) {
        let on = playing(group, t);
        let root = |p: &Playing| lib.find(&p.key.1).and_then(|c| lib.root_at(c, p.at.0));
        // (from one place of the root's to another, faced so as its key began: how far in the
        // world, how much turned)
        let step = |yaw: f32, from: (Vec3, f32), to: (Vec3, f32)| {
            let d = to.0 - from.0;
            // (down too: Emily falling from Havelock's arms to hang by the jib's edge; before, she
            // hung in the air above it)
            (Quat::from_rotation_y(yaw) * Vec3::new(d.z, d.y, -d.x), (to.1 - from.1 + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI)
        };
        let (mut go, mut turn) = (Vec3::ZERO, 0.0);
        let now = on.iter().rev().find(|p| p.walks && p.weight > 0.5).and_then(|p| Some((p, root(p)?)));
        // the last one's end, if it has come to it
        if let Some(k) = self.key.filter(|k| now.as_ref().is_none_or(|(p, _)| p.id != *k)) {
            let (i, k) = (k / 10_000, k % 10_000);
            if let Some(KTrack::Anim(keys)) = group.tracks.get(i) {
                if let (Some(key), Some(c)) = (keys.get(k), keys.get(k).and_then(|k| lib.find(&k.1))) {
                    if let Some(end) = lib.root_at(c, lib.duration(c)).filter(|_| t > key.0) {
                        (go, turn) = step(self.yaw, self.at, end);
                    }
                }
            }
            self.key = None;
        }
        if let Some((p, at)) = now {
            if self.key != Some(p.id) {
                *self = RootWalk { key: Some(p.id), yaw: yaw + turn, at: root(&Playing { at: (p.key.2.max(0.0), 0.0, false), key: p.key, ..*p }).unwrap_or_default() };
            }
            // (gone back in its key: started over)
            if at.0.x.abs() + 0.05 < self.at.0.x.abs() && p.at.0 < 0.2 {
                self.at = at;
            }
            let more = step(self.yaw, self.at, at);
            self.at = at;
            (go, turn) = (go + more.0, turn + more.1);
        }
        (go, turn)
    }
}

/// Whether a group's animations come and go by weights of their own.
fn weighted(group: &dhcook::format::KInterpGroup) -> bool {
    group.tracks.iter().any(|t| matches!(t, KTrack::AnimWeight(_)))
}

/// What Corvo's arms play `t` into a scene of his: the topmost of his group's clips that shows
/// (its key, sequence, place, pace and whether it loops).
fn arms_key(group: &dhcook::format::KInterpGroup, t: f32) -> Option<(usize, &AnimKey, (f32, f32, bool))> {
    playing(group, t).into_iter().filter(|p| p.weight > 0.01 && !p.key.1.to_ascii_lowercase().ends_with("_face")).max_by(|a, b| (a.weight > 0.5).cmp(&(b.weight > 0.5)).then(a.id.cmp(&b.id))).map(|p| (p.id, p.key, p.at))
}
/// Where a key plays its sequence `t` into the scene: the sequence's time, its pace and whether
/// it loops (stretched along its markers, else from its start offset at its rate); none past a
/// laid out key's end.
fn key_time(key: &(f32, String, f32, f32, bool), stretch: Option<&dhcook::format::KStretch>, t: f32) -> Option<(f32, f32, bool)> {
    let (start, _, offset, rate, looping) = key;
    let rate = rate.max(0.01);
    match stretch {
        Some(s) => s.at((t - start).max(0.0) * rate).map(|(at, pace)| (at, pace * rate, false)),
        None => Some((offset + (t - start).max(0.0) * rate, rate, *looping)),
    }
}

/// What a scene has a group's character look at now: from when, how long, whom, with what and how
/// fast (`SceneLook`).
pub fn look_now(group: &dhcook::format::KInterpGroup, t: f32) -> Option<(f32, f32, &str, u8, f32)> {
    group.tracks.iter().enumerate().find_map(|(i, tr)| {
        let KTrack::LookAt(keys) = tr else { return None };
        let k = keys.iter().position(|k| t >= k.0 && t < k.0 + k.1.max(0.3))?;
        let (part, speed) = match group.tracks.get(i + 1) {
            Some(KTrack::LookAtWays(w)) => w.get(k).copied().unwrap_or((0, 0.5)),
            _ => (0, 0.5),
        };
        Some((keys[k].0, keys[k].1, keys[k].2.as_str(), part, speed))
    })
}

/// An ambient scene's enemy fighting Corvo (no cinematic holding him) breaks off it: its AI
/// takes over. (Not one whose brain holds scenes above its fighting.)
fn broke_off(cine: &crate::script_world::Cinematic, npc: &crate::npc::Npc) -> bool {
    !cine.on && !npc.arms.scene_comply && npc.enemy && npc.alert == crate::npc::Alert::Combat && npc.mode == crate::npc::Mode::Combat
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn play_matinees(
    vm: Option<Res<Vm>>,
    mut st: ResMut<MatineeState>,
    mut fade: ResMut<CinematicFade>,
    mut instances: Query<(Entity, &LevelInstance, &mut Transform, &mut Visibility, Option<&InstanceCollider>), Without<LevelLight>>,
    mut colliders: Query<&mut Transform, (Without<LevelInstance>, Without<LevelLight>, Without<crate::npc::Npc>, Without<Player>, With<bevy_rapier3d::prelude::Collider>)>,
    (mut commands, mut npcs): (
        Commands,
        Query<(Entity, &crate::npc::FromSpawner, &mut crate::anim::Animator, &mut Transform, &mut crate::npc::Npc, Option<&crate::npc::NpcAnim>), (Without<LevelInstance>, Without<LevelLight>)>,
    ),
    mut lights: Query<(&LevelLight, &mut Visibility), Without<LevelInstance>>,
    mut emitters: Query<(Entity, &mut ParticleEmitter)>,
    (time, mut player, mut fog_state, mut light_levels, mut scene_arms, mut tc, mut rtpcs, mut shots): (
        Res<Time>,
        Query<(&mut Transform, &mut Player), (Without<crate::npc::Npc>, Without<LevelInstance>)>,
        ResMut<crate::fog::FogState>,
        ResMut<crate::fxlight::LightLevels>,
        ResMut<SceneArms>,
        ResMut<crate::gameplay::TimeControl>,
        ResMut<crate::audio::Rtpcs>,
        MessageWriter<crate::npc::NpcShot>,
    ),
    (rigs, globals, mut props, cine): (
        Query<(&crate::npc::FromSpawner, &crate::npc::NpcRig)>,
        Query<&GlobalTransform>,
        Query<(Entity, &crate::propanim::PropRig, &mut crate::anim::Animator), Without<crate::npc::FromSpawner>>,
        Res<crate::script_world::Cinematic>,
    ),
) {
    let Some(vm) = vm else { return };
    let plays = vm.matinees();
    st.holds.clear();
    st.camera = None;
    st.platforms.clear();
    scene_arms.0 = None;
    fade.0 = None;
    st.look = None;
    if tc.scene != 1.0 {
        tc.scene = 1.0;
    }
    st.begun.retain(|(op, _), _| plays.iter().any(|p| p.0 == *op));
    let over: Vec<(u32, u32)> = st.ends_off.iter().copied().filter(|(op, _)| !plays.iter().any(|p| p.0 == *op)).collect();
    for (op, a) in over {
        st.ends_off.remove(&(op, a));
        let Some(ka) = vm.g.actors.get(a as usize) else { continue };
        for (ll, mut vis) in &mut lights {
            if ka.lights.contains(&ll.0) {
                *vis = Visibility::Hidden;
            }
        }
        for (_, mut em) in &mut emitters {
            if em.active && ka.particles.contains(&em.index) {
                em.switch(Some(false));
            }
        }
        if std::env::var_os("DH_MATINEE_LOG").is_some() {
            info!("matinee op {op} over: {} switched off", ka.name);
        }
    }
    let mut scripted: HashSet<Entity> = HashSet::new();
    let mut handed: HashSet<Entity> = HashSet::new();
    let ppos = player.single().ok().map(|(t, _)| t.translation);
    if plays.is_empty() {
        // scenes over: their characters go back to their own behaviour
        for (e, _) in st.npc_keys.drain() {
            commands.entity(e).try_remove::<crate::npc::ScriptedAnim>();
        }
        for e in st.scene_npcs.drain() {
            commands.entity(e).try_remove::<crate::npc::ScriptedAnim>();
        }
        for e in st.lookers.drain() {
            commands.entity(e).try_remove::<crate::npc::SceneLook>();
        }
        for e in st.hands.drain() {
            if let Ok((.., mut npc, _)) = npcs.get_mut(e) {
                npc.scene_hands = [None; 2];
            }
        }
        st.look_from.clear();
        st.held_for.clear();
        st.ride_yaw = None;
        st.mat_last.clear();
        st.fired.clear();
        st.toggled.clear();
        st.npc_walk.clear();
        st.staged.clear();
        st.ride_base.clear();
        st.player_stage = None;
        st.player_staged.clear();
        let held = std::mem::take(&mut st.player_held);
        if st.player_base.take().is_some() | held {
            if let Ok((_, mut p)) = player.single_mut() {
                p.locked = false;
            }
        }
        st.player_released |= held;
        return;
    }
    if st.by_instance.is_empty() {
        st.by_instance = instances.iter().map(|(e, li, _, _, c)| (li.index, (e, c.map(|c| c.0)))).collect();
    }
    let g = vm.g.clone();
    if std::env::var("DH_MATINEE_LOG").is_ok() {
        static LAST: std::sync::Mutex<f32> = std::sync::Mutex::new(0.0);
        let mut last = LAST.lock().unwrap();
        if vm.time - *last > 2.0 {
            *last = vm.time;
            for (op, mi, t, binds) in &plays {
                let names: Vec<String> = binds
                    .iter()
                    .map(|(gi, a)| {
                        let gn = g.matinees.get(*mi as usize).and_then(|m| m.groups.get(*gi as usize)).map(|gr| gr.name.clone()).unwrap_or_default();
                        format!("{gn}={:?}", a.iter().filter_map(|x| g.actors.get(*x as usize)).map(|ka| format!("{}({} inst)", ka.name, ka.instances.len())).collect::<Vec<_>>())
                    })
                    .collect();
                info!("matinee op {op} #{mi} t={t:.1}: {names:?}");
            }
        }
    }
    let mut cam: Option<(Transform, f32)> = None;
    let dt = time.delta_secs();
    let player_pos = player.single().ok().map(|(t, _)| t.translation);
    let mut player_rides = false;
    let mut player_scene = false;
    let npc_pos: HashMap<u32, Vec3> = npcs.iter().filter(|x| !x.4.is_down()).map(|x| (x.1 .0, x.3.translation)).collect();
    // each character's scene: of those binding it to a group with animation keys, the one
    // started last, as the latest group instance registered with the pawn takes its stack
    // (two at once had each restarted its clip every frame: the Empress froze in the first
    // second of her death as the assassination's scene and the one before it both held her)
    let mut owner: HashMap<u32, u32> = HashMap::new();
    for (op, mi, _, binds) in &plays {
        let Some(m) = g.matinees.get(*mi as usize) else { continue };
        for (gi, actors) in binds.iter() {
            let animates = m.groups.get(*gi as usize).is_some_and(|gr| gr.tracks.iter().any(|tr| matches!(tr, KTrack::Anim(k) if !k.is_empty())));
            if animates {
                for s in actors.iter().filter_map(|a| g.actors.get(*a as usize).and_then(|ka| ka.spawner)) {
                    owner.insert(s, *op);
                }
            }
        }
    }
    for (op, mi, t, binds) in plays {
        let Some(m): Option<&KMatinee> = g.matinees.get(mi as usize) else { continue };
        // a distraction's scene (`ESAP_Distractor`): the character is the distraction's to
        // move (distraction.rs, with its loops); the scene carries the props and effects
        let drives_pawns = !matches!(g.ops.get(op as usize).and_then(|o| o.props.get("m_AIBehaviorPriority")), Some(dhcook::format::KVal::Str(p)) if p == "ESAP_Distractor");
        let set = |k: &str| matches!(g.ops.get(op as usize).and_then(|o| o.props.get(k)), Some(dhcook::format::KVal::Bool(true)));
        let goes_on = set("bNoResetOnRewind") && set("bRewindOnPlay");
        // where each camera group's actor is now
        let mut group_tm: HashMap<u32, (Mat4, f32)> = HashMap::new();
        // `InterpTrackAttachment`: a group's character carries the actors of another group on
        // a bone (a glass in the hand, a cigarette, a letter); what each carried group's
        // actors move by now (Bevy space). A prop carried by a prop keeps its place on it.
        let mut rides: HashMap<u32, Mat4> = HashMap::new();
        // what the actors based on a moved one (`riders`, by instance) move by now: a stage mark
        // standing in a lift (the lighthouse's) carries the player staged on it
        let mut rider_moves: HashMap<u32, Mat4> = HashMap::new();
        for (gi, actors) in binds {
            let Some(KTrack::Move { pos, rot, relative }) = m.groups.get(*gi as usize).and_then(|gr| gr.tracks.iter().find(|tr| matches!(tr, KTrack::Move { .. }))) else { continue };
            for &a in actors {
                let Some(ka) = g.actors.get(a as usize).filter(|ka| !ka.riders.is_empty()) else { continue };
                let init = *st.initial.entry(a).or_insert_with(|| actor_tm(ka));
                let delta = ue_to_bevy(move_tm(pos, rot, *relative, init, t) * init.inverse());
                for &i in &ka.riders {
                    rider_moves.insert(i, delta);
                }
            }
        }
        let first_actor = |gi: u32| binds.iter().find(|b| b.0 == gi).and_then(|b| b.1.first()).copied();
        for _ in 0..3 {
            for (gi, _) in binds {
                let Some(group) = m.groups.get(*gi as usize) else { continue };
                for tr in &group.tracks {
                    let KTrack::Attach { target, keys } = tr else { continue };
                    let Some(k) = keys.iter().rev().find(|k| k.0 <= t + 1e-4).filter(|k| k.1) else { continue };
                    let Some(tg) = m.groups.iter().position(|gr| gr.name.eq_ignore_ascii_case(target)).map(|x| x as u32) else { continue };
                    if rides.contains_key(&tg) || tg == *gi {
                        continue;
                    }
                    // the player's group rides without a binding
                    let target_player = m.groups.get(tg as usize).is_some_and(|gr| gr.player);
                    let Some(oa) = first_actor(*gi) else { continue };
                    let ta = first_actor(tg);
                    if ta.is_none() && !target_player {
                        continue;
                    }
                    let Some(owner) = g.actors.get(oa as usize) else { continue };
                    let rider_init = match ta.and_then(|ta| g.actors.get(ta as usize).map(|r| (ta, r))) {
                        Some((ta, rider)) => ue_to_bevy(*st.initial.entry(ta).or_insert_with(|| actor_tm(rider))),
                        None => Mat4::IDENTITY,
                    };
                    let owner_init = *st.initial.entry(oa).or_insert_with(|| actor_tm(owner));
                    let local = ue_to_bevy(Mat4::from_translation(Vec3::from(k.3)) * rot_matrix(k.4));
                    let bone = owner
                        .spawner
                        .and_then(|s| rigs.iter().find(|(f, _)| f.0 == s))
                        .and_then(|(_, rig)| rig.attachment(&k.2))
                        .and_then(|(j, at)| globals.get(j).ok().map(|gt| (gt, at)))
                        .map(|(gt, at)| {
                            let (_, r, p) = gt.to_scale_rotation_translation();
                            Mat4::from_rotation_translation(r, p) * at.to_matrix()
                        })
                        .or_else(|| {
                            // A bound actor uses its initial transform to turn a
                            // socket's world placement into a movement delta.
                            // Player and NPC capsule origins differ from model
                            // socket origins; those retain their stage-mark path.
                            if target_player || ta.and_then(|a| g.actors.get(a as usize)).is_some_and(|a| a.spawner.is_some()) {
                                return None;
                            }
                            props.iter().find(|(_, rig, _)| rig.actor == oa)
                                .and_then(|(_, rig, _)| rig.attachment(&k.2))
                                .and_then(|(joint, socket)| globals.get(joint).ok().map(|g| g.to_matrix() * socket.to_matrix()))
                        });
                    let delta = match bone {
                        Some(b) => Some(b * local * rider_init.inverse()),
                        None => rides
                            .get(gi)
                            .copied()
                            .or_else(|| {
                                group.tracks.iter().find_map(|tr| match tr {
                                    KTrack::Move { pos, rot, relative } => Some(ue_to_bevy(move_tm(pos, rot, *relative, owner_init, t) * owner_init.inverse())),
                                    _ => None,
                                })
                            })
                            // (a carrier based on a moved actor goes with it: the lighthouse lift's
                            // `Faketeleport` carrying the player up the shaft)
                            .or_else(|| owner.instances.iter().find_map(|i| rider_moves.get(i)).copied())
                            .map(|d| if k.2.to_ascii_lowercase().contains("root") { d * ue_to_bevy(owner_init) * local * rider_init.inverse() } else { d }),
                    };
                    if let Some(d) = delta {
                        rides.insert(tg, d);
                    }
                }
            }
        }
        for (gi, actors) in binds {
            let Some(group) = m.groups.get(*gi as usize) else { continue };
            for &a in actors {
                let Some(ka) = g.actors.get(a as usize) else { continue };
                let init = *st.initial.entry(a).or_insert_with(|| actor_tm(ka));
                let mut tm = init;
                let mut fov = if ka.fov > 0.0 { ka.fov } else { 90.0 };
                // instances follow the actor (and their colliders); carried, it goes where the
                // bone takes it
                let mut delta = rides.get(gi).copied();
                if let Some(d) = delta {
                    // (carried, it is where its carrier's bone has it: a camera on the Outsider
                    // dream's fake Corvo's `Camera_Socket` looks up at the Outsider as his head
                    // does; before, the shot stayed where the camera was placed, at his waist)
                    tm = bevy_to_ue(d) * init;
                } else {
                    if let Some(KTrack::Move { pos, rot, relative }) = group.tracks.iter().find(|tr| matches!(tr, KTrack::Move { .. })) {
                        // (played again it goes on from where the last left it, not from its first
                        // start: Coldridge's cell doors, one scene opening them and another
                        // shutting them)
                        let start = if goes_on {
                            // (as far as it now is from its place, which a save keeps too)
                            let moved = ka.instances.iter().find_map(|i| {
                                let &(e, _) = st.by_instance.get(i)?;
                                Some(instances.get(e).ok()?.2.to_matrix() * st.base.get(&e)?.to_matrix().inverse())
                            });
                            let now = moved.map_or(init, |d| bevy_to_ue(d) * init);
                            *st.begun.entry((op, a)).or_insert(now)
                        } else {
                            init
                        };
                        tm = move_tm(pos, rot, *relative, start, t);
                        delta = Some(ue_to_bevy(tm * init.inverse()));

                        if goes_on && std::env::var_os("DH_MATINEE_LOG").is_some() {
                            info!("matinee op {op} t={t:.2}: {} {:.0} from its place", ka.name, (tm.w_axis - init.w_axis).truncate());
                        }
                    }
                }
                // its size along its own axes, a lift's ropes paid out as it goes down
                // (`InterpTrackVectorProp`'s `DrawScale3D`)
                let grown = group.tracks.iter().find_map(|tr| match tr {
                    KTrack::Color { prop, points } if prop.eq_ignore_ascii_case("DrawScale3D") => eval(points, t),
                    _ => None,
                });
                let grown = grown.map(|v| ue_to_bevy(init * Mat4::from_scale(Vec3::from(v) / Vec3::from(ka.scale.unwrap_or([1.0; 3]))) * init.inverse())).filter(|g| g.is_finite());
                if let Some(delta) = delta.or(grown.map(|_| Mat4::IDENTITY)) {
                    // carried effects (smoke on a cigarette)
                    if !ka.particles.is_empty() || !ka.fx_riders.is_empty() {
                        for (pe, mut em) in &mut emitters {
                            if ka.particles.contains(&em.index) || ka.fx_riders.contains(&em.index) {
                                let base = *st.base.entry(pe).or_insert_with(|| Transform::from_matrix(em.xf()));
                                em.set_xf(delta * base.to_matrix());
                            }
                        }
                    }
                    for &i in &ka.riders {
                        rider_moves.insert(i, delta);
                    }
                    for &i in ka.instances.iter().chain(&ka.riders) {
                        let Some(&(e, col)) = st.by_instance.get(&i) else { continue };
                        for ent in [Some(e), col].into_iter().flatten() {
                            let base = match st.base.get(&ent) {
                                Some(b) => *b,
                                None => {
                                    let b = if ent == e {
                                        instances.get(e).map(|x| *x.2).unwrap_or_default()
                                    } else {
                                        colliders.get(ent).map(|x| *x).unwrap_or_default()
                                    };
                                    st.base.insert(ent, b);
                                    b
                                }
                            };
                            let new = match grown.filter(|_| ent == e && ka.instances.contains(&i)) {
                                Some(g) => Transform::from_matrix(delta * g * base.to_matrix()),
                                None => Transform::from_matrix(delta * base.to_matrix()),
                            };
                            if ent == e {
                                if let Ok((_, _, mut tf, _, _)) = instances.get_mut(e) {
                                    *tf = new;
                                }
                            } else if let Ok(mut tf) = colliders.get_mut(ent) {
                                // remember the motion: whoever stands on it rides along
                                let prev = *tf;
                                if prev.translation != new.translation || prev.rotation != new.rotation {
                                    st.record_platform_motion(ent, prev, new);
                                }
                                *tf = new;
                            }
                        }
                    }
                }
                for (ti, tr) in group.tracks.iter().enumerate() {
                    match tr {
                        KTrack::Visibility(keys) => {
                            if let Some(show) = latest(keys, t) {
                                for &i in &ka.instances {
                                    if let Some(&(e, _)) = st.by_instance.get(&i) {
                                        if let Ok((_, _, _, mut vis, _)) = instances.get_mut(e) {
                                            *vis = if show { Visibility::Inherited } else { Visibility::Hidden };
                                        }
                                    }
                                }
                            }
                        }
                        KTrack::Toggle(keys) => {
                            if matches!(group.tracks.get(ti + 1), Some(KTrack::ToggleEndsOff)) {
                                st.ends_off.insert((op, a));
                            }
                            if let Some(on) = latest(keys, t) {
                                for (ll, mut vis) in &mut lights {
                                    if ka.lights.contains(&ll.0) {
                                        *vis = if on { Visibility::Inherited } else { Visibility::Hidden };
                                    }
                                }
                                // (each "On" and "Trigger" sets it off afresh: a smoker's puffs)
                                let past = keys.iter().filter(|k| k.0 <= t + 1e-4).count();
                                let again = st.toggled.insert((op, *gi, ti as u32, a), past).unwrap_or(0) < past;
                                let set: HashSet<u32> = ka.particles.iter().copied().collect();
                                for (_, mut em) in &mut emitters {
                                    if set.contains(&em.index) && (em.active != on || on && again) {
                                        em.switch(Some(on));
                                    }
                                }
                            }
                        }
                        KTrack::Float { prop, points } if prop.eq_ignore_ascii_case("FOVAngle") => {
                            if let Some(v) = eval(points, t) {
                                fov = v[0];
                            }
                        }
                        // a fog actor's layer (`DisFogComponent0.Opacity`: the Tower's boat ride
                        // clears the river fog)
                        KTrack::Float { prop, points } if prop.starts_with("DisFogComponent") => {
                            if let (Some(layer), Some(v)) = (ka.fog, eval(points, t)) {
                                let field = prop.rsplit('.').next().unwrap_or("").to_string();
                                fog_state.overrides.insert((layer as usize, field), v[0]);
                            }
                        }
                        // (and its colour: the sewers' fog as Granny Rags' lair opens)
                        KTrack::Color { prop, points } if prop.starts_with("DisFogComponent") => {
                            if let (Some(layer), Some(v)) = (ka.fog, eval(points, t)) {
                                for (i, c) in ["LightColor.r", "LightColor.g", "LightColor.b"].iter().enumerate() {
                                    fog_state.overrides.insert((layer as usize, c.to_string()), v[i]);
                                }
                            }
                        }
                        // a light's brightness (flickers, lightning)
                        KTrack::Float { prop, points } if prop.ends_with(".Brightness") => {
                            if let Some(v) = eval(points, t) {
                                for &li in &ka.lights {
                                    light_levels.want.insert(li, v[0]);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                group_tm.entry(*gi).or_insert((tm, fov));
                // scripted scenes: the NPC of a spawner plays the group's animations
                if let (true, Some(s)) = (drives_pawns && owner.get(&ka.spawner.unwrap_or(u32::MAX)).is_none_or(|o| *o == op), ka.spawner) {
                    if group.tracks.iter().any(|tr| matches!(tr, KTrack::Anim(_))) {
                        for (e, from, mut animator, mut ntf, mut npc, nanim) in &mut npcs {
                            if from.0 != s || npc.is_down() {
                                continue;
                            }
                            if broke_off(&cine, &npc) {
                                continue;
                            }
                            scripted.insert(e);
                            // (posed while within the characters' 80 m, as their own animation
                            // is: one frozen far off as its scene took it stayed so, in its bind
                            // pose, once Corvo came near, the scene's clips playing on unseen)
                            let far = ppos.is_some_and(|p| p.distance_squared(ntf.translation) > 80.0 * 80.0);
                            if animator.frozen != far {
                                animator.frozen = far;
                            }
                            // the stage mark: where the scene puts the character
                            if !group.stage_mark.is_empty() && st.staged.insert((op, e)) {
                                let mark = m.groups.iter().position(|gr| gr.name.eq_ignore_ascii_case(&group.stage_mark));
                                let actor = mark.and_then(|mi| binds.iter().find(|b| b.0 == mi as u32)).and_then(|b| b.1.first()).and_then(|a| g.actors.get(*a as usize));
                                if let Some(m) = actor {
                                    let off = (Vec3::from(m.position) - ntf.translation).with_y(0.0).length();
                                    if off > 0.5 {
                                        info!("scene {}#{op}: {} starts {off:.1} m from its mark", g.ops[op as usize].name, npc.name);
                                    }
                                }
                                if let Some(mark) = actor.filter(|m| m.spawner != Some(s)) {
                                    ntf.translation = Vec3::from(mark.position) + Vec3::Y * (crate::npc::NPC_CENTER + 0.05);
                                    npc.yaw = mark.yaw;
                                    ntf.rotation = Quat::from_rotation_y(mark.yaw);
                                }
                            }
                            let was = st.npc_keys.get(&e).filter(|k| k.0 == mi).map(|k| k.1);
                            let idle = nanim.and_then(|n| n.stand_clip(&animator));
                            let Some(k) = play_group(group, t, &mut animator, was, idle) else {
                                // (a clip its sets don't have: the scene can't move it)
                                if std::env::var("DH_MATINEE_LOG").is_ok() || std::env::var("DH_MISSING_CLIP_LOG").is_ok() {
                                    for p in playing(group, t) {
                                        let seq = &p.key.1;
                                        if animator.lib.find(seq).is_none() && st.missing.insert((mi, seq.clone())) {
                                            info!("matinee #{mi}: {} ({}, {} sets) has no clip {seq}", ka.name, npc.pawn, animator.lib.set_count());
                                        }
                                    }
                                }
                                continue;
                            };
                            if std::env::var("DH_MATINEE_LOG").is_ok() {
                                let lib = animator.lib.clone();
                                if was != Some(k) {
                                    info!("matinee #{mi}: {} plays {} at t={t:.1}", ka.name, animator.current().map(|c| lib.clip(c.clip).name.clone()).unwrap_or_default());
                                }
                                if !animator.stack.is_empty() && (t * 2.0).fract() < 0.02 {
                                    info!("matinee #{mi}: {} stacks {:?}", ka.name, animator.stack.iter().map(|s| format!("{} {:.1} x{:.2}", lib.clip(s.clip).name, s.t, s.weight)).collect::<Vec<_>>());
                                }
                            }
                            // (its clips' roots walk it: "Morgan_SC_Brothel_SteamAttack" 3.4 m)
                            let lib = animator.lib.clone();
                            let (go, turn) = st.walks.entry(e).or_default().step(group, t, &lib, npc.yaw);
                            if go != Vec3::ZERO || turn != 0.0 {
                                ntf.translation += go;
                                npc.yaw += turn;
                                ntf.rotation = Quat::from_rotation_y(npc.yaw);
                            }
                            if was == Some(k) {
                                continue;
                            }
                            st.npc_keys.insert(e, (mi, k));
                            commands.entity(e).try_insert(crate::npc::ScriptedAnim);
                        }
                    }
                }
                // a prop the scene animates (the gangway lowering)
                if ka.device.is_some() {
                    if let Some(keys) = group.tracks.iter().find_map(|tr| if let KTrack::Anim(k) = tr { Some(k) } else { None }) {
                        if let Some(k) = keys.iter().rposition(|k| k.0 <= t + 1e-4) {
                            let (start, seq, offset, rate, looping) = &keys[k];
                            for (e, pr, mut animator) in &mut props {
                                if pr.actor != a || st.prop_keys.get(&e) == Some(&(mi, k)) {
                                    continue;
                                }
                                let Some(clip) = animator.lib.find(seq) else { continue };
                                if std::env::var("DH_MATINEE_LOG").is_ok() {
                                    info!("matinee #{mi}: prop {} plays {seq} at t={t:.1}", ka.name);
                                }
                                animator.restart(clip, *looping, rate.max(0.01), 0.0);
                                animator.seek(offset + (t - start).max(0.0) * rate);
                                st.prop_keys.insert(e, (mi, k));
                            }
                        }
                    }
                }
                // carried characters (riding a boat), from where the scene put them
                if let (Some(s), Some(delta)) = (ka.spawner, rides.get(gi).copied()) {
                    for (e, from, _, mut ntf, mut npc, _) in &mut npcs {
                        if from.0 != s || npc.is_down() {
                            continue;
                        }
                        let base = *st.ride_base.entry(e).or_insert(*ntf);
                        let new = Transform::from_matrix(delta * base.to_matrix());
                        ntf.translation = new.translation;
                        ntf.rotation = new.rotation;
                        npc.yaw = new.rotation.to_euler(EulerRot::YXZ).0;
                        scripted.insert(e);
                        st.scene_npcs.insert(e);
                        commands.entity(e).try_insert(crate::npc::ScriptedAnim);
                    }
                }
            }
        }
        // the scene's materials and sound parameters (`InterpTrackFloatMaterialParam` and its
        // vector kind, `InterpTrackAkRTPC`), whatever its groups are bound to
        for (gi, gr) in m.groups.iter().enumerate() {
            for (ti, tr) in gr.tracks.iter().enumerate() {
                match tr {
                    KTrack::MatParam { materials, param, points, vector } => {
                        let Some(v) = eval(points, t) else { continue };
                        if st.mat_last.insert((mi, gi, ti), v) != Some(v) {
                            let v = if *vector { v } else { [v[0]; 3] };
                            st.mat_params.extend(materials.iter().map(|x| (x.clone(), param.clone(), v, *vector)));
                        }
                    }
                    KTrack::Rtpc { name, points } => {
                        if let Some(v) = eval(points, t) {
                            rtpcs.0.insert(crate::audio::event_id(name), v[0]);
                        }
                    }
                    _ => {}
                }
            }
        }
        // time itself (`InterpTrackSlomo`)
        if let Some(v) = eval(&m.slomo, t) {
            tc.scene = v[0].clamp(0.01, 4.0);
        }
        // what it has its characters hold, and fire (`InterpTrackAIControl`)
        // (empty hands first where the scene is told so, `m_bForcesUndrawBeforePlaying`: Timsh's
        // guests, Slackjaw)
        let undrawn = matches!(g.ops[op as usize].props.get("m_bForcesUndrawBeforePlaying"), Some(dhcook::format::KVal::Bool(true))).then_some(false);
        for (gi, actors) in binds.iter().filter(|_| drives_pawns) {
            let Some(gr) = m.groups.get(*gi as usize) else { continue };
            let keys = match gr.tracks.iter().find_map(|tr| if let KTrack::AiControl(k) = tr { Some(k.as_slice()) } else { None }) {
                Some(k) => k,
                None if gr.ai && undrawn.is_some() => &[],
                None => continue,
            };
            let past = || keys.iter().filter(|k| k.0 <= t);
            let hands = [past().filter_map(|k| k.1.primary).last().or(undrawn), past().filter_map(|k| k.1.secondary).last().or(undrawn)];
            for s in actors.iter().filter_map(|a| g.actors.get(*a as usize)?.spawner) {
                for (e, from, _, ntf, mut npc, _) in &mut npcs {
                    if from.0 != s || npc.is_down() {
                        continue;
                    }
                    if npc.scene_hands != hands {
                        npc.scene_hands = hands;
                    }
                    handed.insert(e);
                    for (k, (at, key)) in keys.iter().enumerate() {
                        let Some(target) = &key.fire else { continue };
                        if *at > t || !st.fired.insert((op, *gi as usize, k)) || t - at > 0.5 {
                            continue;
                        }
                        // (at the thing a group of the scene stands for, or at himself)
                        let from = ntf.translation + Vec3::Y * 0.5;
                        let there = m.groups.iter().position(|gr| gr.name.eq_ignore_ascii_case(target)).and_then(|i| binds.iter().find(|b| b.0 == i as u32)).and_then(|b| b.1.first()).and_then(|a| g.actors.get(*a as usize));
                        let to = there.map(|a| Vec3::from(a.position)).unwrap_or(from + Vec3::Y * 0.25);
                        shots.write(crate::npc::NpcShot { from, to, bow: false, miss: false, saw: false });
                        if std::env::var("DH_MATINEE_LOG").is_ok() {
                            info!("matinee #{mi} at {t:.2}: {} fires at {target}", npc.name);
                        }
                    }
                }
            }
        }
        // Corvo's arms play the player group's animation keys
        if let Some(gr) = m.groups.iter().find(|gr| gr.player) {
            // (past a laid out key's end, none: he is himself again)
            if let Some((k, key, (s, pace, looping))) = arms_key(gr, t) {
                scene_arms.0 = Some((key.1.clone(), s, looping, pace.max(0.01), (mi, k)));
            }
        }
        // the player riding (a boat): from the player group's stage mark, carried along, the
        // controls held until it lets go
        if let Some(pg) = m.groups.iter().position(|gr| gr.player) {
            // let go: the original steps Corvo off with the player group's animation
            // (`m_bSnapToRootBoneLocationWhenFinished`); here, onto the scene's drop area
            if !rides.contains_key(&(pg as u32)) && st.player_base.is_some() && st.player_ride == Some(op) {
                st.player_base = None;
                st.player_ride = None;
                if let Ok((mut pt, mut p)) = player.single_mut() {
                    p.locked = false;
                    let drop = m
                        .groups
                        .iter()
                        .position(|gr| gr.name.to_ascii_lowercase().contains("droparea"))
                        .and_then(|di| binds.iter().find(|b| b.0 == di as u32))
                        .and_then(|b| b.1.first())
                        .and_then(|a| g.actors.get(*a as usize));
                    if let Some(d) = drop {
                        pt.translation = Vec3::from(d.position) + Vec3::Y * (crate::player::STAND_HALF + crate::player::RADIUS + 0.1);
                        p.velocity = Vec3::ZERO;
                    }
                }
            }
            // not riding: blended onto the group's stage mark as the scene starts, facing its
            // way (`InterpGroupPlayer.m_fTimeToBlendToStageMark`, 0.2 s), as the original's
            // player group does; its animation is laid out from there (Corvo handing the
            // Empress the letter: before, he gave it from wherever he stood, behind her)
            // (one that carries him, a boat's, puts him there itself)
            let carried = m.groups.iter().any(|gr| gr.tracks.iter().any(|tr| matches!(tr, KTrack::Attach { target, .. } if target.eq_ignore_ascii_case(&m.groups[pg].name))));
            // (and held there while it plays, his group's soiree state: no walking off; before,
            // he walked on as the scene played and handed the letter from behind the Empress)
            if !carried && !m.groups[pg].stage_mark.is_empty() {
                player_scene = true;
            }
            if !carried && !st.player_staged.contains(&op) && std::env::var_os("DH_NO_STAGE").is_none() {
                let mark = m.groups[pg].stage_mark.as_str();
                let actor = (!mark.is_empty())
                    .then(|| m.groups.iter().position(|gr| gr.name.eq_ignore_ascii_case(mark)))
                    .flatten()
                    .and_then(|mi| binds.iter().find(|b| b.0 == mi as u32))
                    .and_then(|b| b.1.first())
                    .and_then(|a| g.actors.get(*a as usize));
                if let (Some(a), Ok((pt, p))) = (actor, player.single()) {
                    let to = Vec3::from(a.position) + Vec3::Y * (crate::player::STAND_HALF + crate::player::RADIUS + 0.05);
                    st.player_stage = Some((op, pt.translation, p.yaw, p.pitch, to, a.yaw, 0.0));
                    st.player_staged.insert(op);
                    if std::env::var("DH_MATINEE_LOG").is_ok() {
                        info!("matinee #{mi} (op {op}) at {t:.2}: the player onto {} at {to:.2}, yaw {:.2}", a.name, a.yaw);
                    }
                }
            }
            // (the mark carried by what it is based on: the lighthouse's lift rising with him;
            // before, he stayed at its foot as it rose and fell to his death)
            let mark_move = {
                let mark = m.groups[pg].stage_mark.as_str();
                (!mark.is_empty())
                    .then(|| m.groups.iter().position(|gr| gr.name.eq_ignore_ascii_case(mark)))
                    .flatten()
                    .and_then(|mi| binds.iter().find(|b| b.0 == mi as u32))
                    .and_then(|b| b.1.first())
                    .and_then(|a| g.actors.get(*a as usize))
                    .and_then(|a| a.instances.iter().find_map(|i| rider_moves.get(i)).copied())
                    .unwrap_or(Mat4::IDENTITY)
            };
            if let Some((sop, from, from_yaw, from_pitch, to, to_yaw, k)) = st.player_stage.filter(|s| s.0 == op && s.6 < 1.0) {
                let to_now = mark_move.transform_point3(to);
                // (over a few frames however long the first: the scripts' teleport in the scene's first
                // frame, the Tower's to where the Empress's death was once staged, gives way to it)
                let k = (k + dt.min(0.05) / 0.2).min(1.0);
                if let Ok((mut pt, mut p)) = player.single_mut() {
                    let turn = (to_yaw - from_yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                    pt.translation = from.lerp(to_now, k);
                    p.yaw = from_yaw + turn * k;
                    p.pitch = from_pitch * (1.0 - k);
                    p.velocity = Vec3::ZERO;
                }
                if std::env::var("DH_MATINEE_LOG").is_ok() {
                    info!("matinee #{mi}: the player's blend to its mark {k:.2}");
                }
                st.player_stage = Some((sop, from, from_yaw, from_pitch, to, to_yaw, k));
            } else if let Some((_, _, _, _, to, to_yaw, _)) = st.player_stage.filter(|s| s.0 == op) {
                // (then kept there while it plays, its keys laid out from it: the scripts'
                // teleport of him as it began, to where the scene was once staged, gives way)
                let to = mark_move.transform_point3(to);
                if let Ok((mut pt, mut p)) = player.single_mut() {
                    if pt.translation.distance(to) > 0.05 {
                        pt.translation = to;
                        p.yaw = to_yaw;
                        p.velocity = Vec3::ZERO;
                    }
                }
            }
            if let (Some(delta), Ok((mut pt, mut p))) = (rides.get(&(pg as u32)).copied(), player.single_mut()) {
                st.player_ride = Some(op);
                let base = *st.player_base.get_or_insert_with(|| {
                    let mark = m.groups[pg].stage_mark.as_str();
                    let actor = (!mark.is_empty())
                        .then(|| m.groups.iter().position(|gr| gr.name.eq_ignore_ascii_case(mark)))
                        .flatten()
                        .and_then(|mi| binds.iter().find(|b| b.0 == mi as u32))
                        .and_then(|b| b.1.first())
                        .and_then(|a| g.actors.get(*a as usize));
                    match actor {
                        Some(a) => {
                            p.yaw = a.yaw;
                            Transform::from_translation(Vec3::from(a.position) + Vec3::Y * (crate::player::STAND_HALF + crate::player::RADIUS + 0.05)).with_rotation(Quat::from_rotation_y(a.yaw))
                        }
                        None => *pt,
                    }
                });
                let new = Transform::from_matrix(delta * base.to_matrix());
                pt.translation = new.translation;
                // (and turns with it, his look about it kept)
                let heading = new.rotation.to_euler(EulerRot::YXZ).0;
                if let Some(was) = st.ride_yaw.replace(heading) {
                    p.yaw += (heading - was + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                }
                p.locked = true;
                p.velocity = Vec3::ZERO;
                player_rides = true;
            }
            // how far he may look about the way the scene has him face (none before its first
            // key): the Empress's greeting 20 degrees, Samuel's boat all round, the branding's
            // iron not at all
            if let Some(keys) = m.groups[pg].tracks.iter().find_map(|tr| if let KTrack::Look(k) = tr { Some(k) } else { None }) {
                let faced = if rides.contains_key(&(pg as u32)) { st.ride_yaw } else { st.player_stage.filter(|s| s.0 == op).map(|s| s.5) };
                let now = player.single().map(|(_, p)| p.yaw).unwrap_or(0.0);
                let yaw = faced.unwrap_or_else(|| *st.look_from.entry(op).or_insert(now));
                st.look = Some(SceneLook::new(yaw, latest(keys, t).unwrap_or([0.0; 4])));
            }
        }
        // scene movement: characters walk to their marks and turn to face one another
        for (gi, actors) in binds.iter().filter(|_| drives_pawns) {
            let Some(group) = m.groups.get(*gi as usize) else { continue };
            let loco = group.tracks.iter().enumerate().find_map(|(i, tr)| {
                let KTrack::Locomotion(keys) = tr else { return None };
                let k = keys.iter().position(|k| t >= k.0 && t < k.0 + k.1.max(0.5))?;
                let (stop, wait) = match group.tracks.get(i + 1) {
                    Some(KTrack::LocoWays(w)) => w.get(k).copied().unwrap_or_default(),
                    _ => Default::default(),
                };
                Some((k, &keys[k], stop, wait))
            });
            let face = group.tracks.iter().find_map(|tr| if let KTrack::FaceTo(k) = tr { k.iter().find(|k| t >= k.0 && t < k.0 + k.1.max(0.3)) } else { None });
            let look = look_now(group, t);
            let feature = group.tracks.iter().find_map(|tr| if let KTrack::Face(k) = tr { Some(k) } else { None });
            if loco.is_none() && face.is_none() && look.is_none() && feature.is_none() {
                continue;
            }
            // a target: the player, or the actor bound to the group of that name (where its
            // character is now)
            let target = |name: &str| -> Option<Vec3> {
                if name.eq_ignore_ascii_case("Player") {
                    return player_pos;
                }
                let tg = m.groups.iter().position(|gr| gr.name.eq_ignore_ascii_case(name))?;
                let a = binds.iter().find(|b| b.0 == tg as u32).and_then(|b| b.1.first()).and_then(|a| g.actors.get(*a as usize))?;
                Some(a.spawner.and_then(|s| npc_pos.get(&s).copied()).unwrap_or(Vec3::from(a.position)))
            };
            for &a in actors {
                let Some(s) = g.actors.get(a as usize).and_then(|ka| ka.spawner) else { continue };
                for (e, from, mut animator, mut ntf, mut npc, nanim) in &mut npcs {
                    if from.0 != s || npc.is_down() || broke_off(&cine, &npc) {
                        continue;
                    }
                    scripted.insert(e);
                    st.scene_npcs.insert(e);
                    commands.entity(e).try_insert(crate::npc::ScriptedAnim);
                    if let Some(keys) = feature {
                        commands.entity(e).try_insert(crate::facefx::SceneFace::new(keys, t));
                    }
                    let pos = ntf.translation;
                    let mut walking = false;
                    if let Some((k, (start, len, gait, to), stop, wait)) = loco {
                        if let Some(tp) = target(to) {
                            let d = (tp - pos).with_y(0.0);
                            if d.length() > stop.max(0.3) {
                                // (the scene waits at the key's end for it to be there, ten
                                // seconds at most: before, it played on from wherever it was)
                                if wait {
                                    let held = st.held_for.entry((op, *gi, k)).or_default();
                                    if t + 0.05 >= start + len.max(0.5) {
                                        *held += dt;
                                    }
                                    if *held < 10.0 {
                                        st.holds.insert(op, start + len.max(0.5) - 0.002);
                                    }
                                }
                                let run = gait.eq_ignore_ascii_case("Run") || gait.eq_ignore_ascii_case("Sprint");
                                // (at its gait's own pace, its feet's)
                                let step = if run { npc.gait[2] } else { npc.gait[0] }.clamp(0.8, 7.0) * dt;
                                ntf.translation += d.normalize() * step.min(d.length());
                                npc.yaw = (-d.x).atan2(-d.z);
                                walking = true;
                                if !st.npc_walk.contains(&e) {
                                    if std::env::var("DH_MATINEE_LOG").is_ok() {
                                        info!("matinee #{mi}: {} walks ({gait}) to {to} ({:.1} m)", npc.name, d.length());
                                    }
                                    if let Some(c) = nanim.and_then(|na| na.gait_clip(run)) {
                                        animator.play(c, true, 1.0, 0.2);
                                    }
                                    st.npc_walk.insert(e);
                                }
                            }
                        }
                    }
                    if !walking && st.npc_walk.remove(&e) {
                        // back to the scene's animation
                        st.npc_keys.remove(&e);
                    }
                    if let (false, Some((_, _, to))) = (walking, face) {
                        if let Some(tp) = target(to) {
                            let d = (tp - pos).with_y(0.0);
                            if d.length() > 0.1 {
                                let want = (-d.x).atan2(-d.z);
                                let dy = (want - npc.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                                npc.yaw += dy.clamp(-3.0 * dt, 3.0 * dt);
                            }
                        }
                    }
                    ntf.rotation = Quat::from_rotation_y(npc.yaw);
                    // the head turns to what it looks at, easing in and out over the key
                    if let Some((start, len, to, part, speed)) = look {
                        if let Some(target) = target(to) {
                            let weight = ((t - start) / 0.4).min((start + len - t) / 0.4).clamp(0.0, 1.0);
                            let who = if to.eq_ignore_ascii_case("Player") {
                                Some(crate::npc::SceneLook::CORVO)
                            } else {
                                m.groups.iter().position(|gr| gr.name.eq_ignore_ascii_case(to)).and_then(|tg| binds.iter().find(|b| b.0 == tg as u32)).and_then(|b| g.actors.get(*b.1.first()? as usize)?.spawner)
                            };
                            commands.entity(e).try_insert(crate::npc::SceneLook { target, who, weight, part, speed });
                            st.lookers.insert(e);
                        }
                    } else if st.lookers.remove(&e) {
                        commands.entity(e).try_remove::<crate::npc::SceneLook>();
                    }
                }
            }
        }
        // director: the camera of the latest cut
        if let Some(name) = latest(&m.cuts.iter().map(|c| (c.0, c.1.as_str())).collect::<Vec<_>>(), t) {
            let gi = m.groups.iter().position(|gr| gr.name.eq_ignore_ascii_case(name));
            if let Some((tm, fov)) = gi.and_then(|gi| group_tm.get(&(gi as u32))) {
                cam = Some((camera_transform(*tm), *fov));
            }
        }
        if let Some(v) = eval(&m.fade, t) {
            fade.0 = Some(v[0].clamp(0.0, 1.0));
        }
    }
    st.camera = cam;
    // the ride let go of the player
    if !player_rides && st.player_base.take().is_some() && !player_scene {
        if let Ok((_, mut p)) = player.single_mut() {
            p.locked = false;
        }
    }
    // his scene held him, and let go
    if std::env::var("DH_MATINEE_LOG").is_ok() && player_scene != st.player_held {
        info!("matinee: player scene {player_scene} (held {}, rides {player_rides})", st.player_held);
    }
    if player_scene {
        if let Ok((_, mut p)) = player.single_mut() {
            p.locked = true;
            p.velocity = Vec3::ZERO;
        }
        st.player_held = true;
    } else if std::mem::take(&mut st.player_held) && !player_rides {
        if let Ok((_, mut p)) = player.single_mut() {
            p.locked = false;
        }
        st.player_released = true;
    }
    if !player_rides {
        st.ride_yaw = None;
    }
    // (their hands their own again)
    let done: Vec<Entity> = st.hands.difference(&handed).copied().collect();
    st.hands = handed;
    for e in done {
        if let Ok((.., mut npc, _)) = npcs.get_mut(e) {
            npc.scene_hands = [None; 2];
        }
    }
    // characters whose scene ended return to their AI
    let ended: Vec<Entity> = st.npc_keys.keys().chain(st.scene_npcs.iter()).filter(|e| !scripted.contains(e)).copied().collect();
    for e in ended {
        st.npc_keys.remove(&e);
        st.walks.remove(&e);
        st.scene_npcs.remove(&e);
        st.npc_walk.remove(&e);
        st.ride_base.remove(&e);
        if st.lookers.remove(&e) {
            commands.entity(e).try_remove::<crate::npc::SceneLook>();
        }
        commands.entity(e).try_remove::<crate::npc::ScriptedAnim>();
    }
}

/// Moving platforms (matinee movers): the player standing on one moves with it, like UE3's
/// actor basing.
fn ride_platforms(
    st: Res<MatineeState>,
    rapier: bevy_rapier3d::plugin::ReadRapierContext,
    mut player: Query<(Entity, &mut Transform, &mut Player)>,
) {
    if st.platforms.is_empty() || st.player_base.is_some() {
        return;
    }
    let Ok((pe, mut t, mut p)) = player.single_mut() else { return };
    let Ok(ctx) = rapier.single() else { return };
    let filter = bevy_rapier3d::prelude::QueryFilter::default().exclude_collider(pe);
    let Some((hit, _)) = ctx.cast_ray(t.translation, Vec3::NEG_Y, 2.2, true, filter) else { return };
    let Some((_, before, after)) = st.platforms.iter().find(|x| x.0 == hit) else { return };
    // a platform put back to where its next scene starts isn't carrying anyone along
    if before.translation.distance(after.translation) > 3.0 {
        return;
    }
    let delta = after.to_matrix() * before.to_matrix().inverse();
    t.translation = delta.transform_point3(t.translation);
    // turn with it (about the vertical)
    let f = delta.transform_vector3(Vec3::NEG_Z).with_y(0.0);
    if f.length_squared() > 1e-6 {
        p.yaw += (-f.x).atan2(-f.z);
    }
}

/// A scene of his own let Corvo go: he stands where its animation left his eye (its camera bone),
/// on the floor below it, where he fits; else, if its mark left him half inside something (the
/// Prison's waking on the cot: the mark is on the cot, the clip ends with him sitting on its edge),
/// on the nearest floor beside it he fits on. Before, he was left half in the cot, his eye half a
/// metre high, rising slowly out of it. (Our reading of the soiree state's exit, not decoded.)
fn settle_released_player(
    mut st: ResMut<MatineeState>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    mut player: Query<(Entity, &mut Transform, &Player)>,
    rapier: bevy_rapier3d::prelude::ReadRapierContext,
) {
    if !std::mem::take(&mut st.player_released) {
        return;
    }
    let (Ok(eye), Ok((pe, mut pt, p)), Ok(ctx)) = (cam.single(), player.single_mut(), rapier.single()) else { return };
    let eye = eye.translation();
    let own = pt.translation + Vec3::Y * p.eye_height;
    use bevy_rapier3d::prelude::{Collider, CollisionGroups, Group, QueryFilter};
    let world = QueryFilter::default().exclude_collider(pe).exclude_sensors().groups(CollisionGroups::new(Group::ALL, crate::level::GROUP_WORLD | crate::level::GROUP_PROP));
    let half = crate::player::STAND_HALF + crate::player::RADIUS;
    let capsule = Collider::capsule_y(crate::player::STAND_HALF, crate::player::RADIUS - 0.02);
    let fits = |at: Vec3| {
        let mut blocked = false;
        ctx.intersect_shape(at, Quat::IDENTITY, &*capsule.raw, world, |_| {
            blocked = true;
            false
        });
        !blocked
    };
    // standing on the floor below a point (from no higher than `from`), if he fits there
    let stand = |x: f32, z: f32, from: f32| -> Option<Vec3> {
        let (_, toi) = ctx.cast_ray(Vec3::new(x, from, z), Vec3::NEG_Y, 3.0, true, world)?;
        let at = Vec3::new(x, from - toi + half + 0.02, z);
        fits(at).then_some(at)
    };
    let log = std::env::var("DH_MATINEE_LOG").is_ok();
    let moved_eye = eye.distance(own) > 0.3 && (eye - pt.translation).with_y(0.0).length() < 2.0;
    let mut to = moved_eye.then(|| stand(eye.x, eye.z, eye.y)).flatten();
    if to.is_none() && !fits(pt.translation) {
        // (the floor about him he fits on, the lowest within a step of his feet, then the
        // nearest: off the cot rather than onto it)
        let feet = pt.translation.y - half;
        let here = pt.translation;
        to = (1..=6)
            .flat_map(|r| (0..12).map(move |a| (r as f32 * 0.2, a as f32 * std::f32::consts::TAU / 12.0)))
            .filter_map(|(r, a)| {
                let at = stand(here.x + r * a.cos(), here.z + r * a.sin(), feet + 0.45 + half)?;
                (at.y - half <= feet + 0.45 && at.y - half >= feet - 0.6).then_some((at, r))
            })
            .min_by(|a, b| ((a.0.y * 10.0).round(), a.1).partial_cmp(&((b.0.y * 10.0).round(), b.1)).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(at, _)| at);
    }
    if log {
        info!("matinee: his scene let him go at {:.2}, his eye at {eye:.2} (his own {own:.2}): to {to:.2?}", pt.translation);
    }
    if let Some(to) = to {
        pt.translation = to;
    }
}

/// The director's camera replaces the player's view (and the first-person model) while a
/// cut-scene plays.
#[allow(clippy::type_complexity)]
fn cinematic_camera(
    mut st: ResMut<MatineeState>,
    mut player: Query<(&GlobalTransform, &mut Player)>,
    mut cams: Query<(&mut Transform, &mut Projection), With<PlayerCamera>>,
    mut view_models: Query<&mut Visibility, Or<(With<ArmsRoot>, With<ViewModel>)>>,
    mut cine: ResMut<crate::script_world::Cinematic>,
) {
    let Ok((pgt, mut p)) = player.single_mut() else { return };
    let Ok((mut ct, mut proj)) = cams.single_mut() else { return };
    // (the HUD and his arms away while the shot is the director's: those set each frame follow)
    if cine.director != st.camera.is_some() {
        cine.director = st.camera.is_some();
    }
    match st.camera {
        Some((world, fov)) => {
            if st.saved.is_none() {
                let f = match &*proj {
                    Projection::Perspective(pp) => pp.fov,
                    _ => 75f32.to_radians(),
                };
                st.saved = Some((*ct, f));
                p.locked = true;
                for mut v in &mut view_models {
                    *v = Visibility::Hidden;
                }
            }
            // the camera is the player's child: express the shot in the player's frame
            let local = pgt.affine().inverse() * world.compute_affine();
            *ct = Transform::from_matrix(local.into());
            if let Projection::Perspective(pp) = &mut *proj {
                // UE FOV is horizontal
                let aspect = pp.aspect_ratio.max(0.1);
                pp.fov = 2.0 * ((fov.to_radians() * 0.5).tan() / aspect).atan();
            }
        }
        None => {
            if let Some((t, f)) = st.saved.take() {
                *ct = t;
                if let Projection::Perspective(pp) = &mut *proj {
                    pp.fov = f;
                }
                p.locked = false;
                for mut v in &mut view_models {
                    *v = Visibility::Inherited;
                }
            }
        }
    }
}
