//! Playback of the original animations (cooked from the game's AnimSets) on character rigs.
//!
//! Clips are stored as sparse keyframes per bone; frames between keys interpolate linearly,
//! exactly as the original Edge runtime does. An [`Animator`] has a base layer, an upper-body
//! layer and an overlay layer; each plays one clip at a time and crossfades from the previous
//! one. The upper-body and overlay layers only affect the bones their clips animate, within
//! their masks if they have one (a character's upper body, the arms' left arm casting a power).

use crate::audio::SoundParams;
use bevy::prelude::*;
use dhcook::format::{AnimClip, AnimFile, SkeletonDef};
use std::collections::HashMap;
use std::sync::Arc;

pub struct AnimPlugin;

impl Plugin for AnimPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, pose_animators.in_set(AnimPose).before(TransformSystems::Propagate));
    }
}

/// Animated poses are written to the joints' transforms.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct AnimPose;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct ClipId {
    set: u16,
    clip: u16,
}

/// The clips available to one skeleton, bound to its joints.
pub struct CharAnims {
    sets: Vec<Arc<AnimFile>>,
    /// the sets' names (their anim sets' paths), when known
    set_names: Vec<String>,
    /// per set: file bone -> skeleton joint
    maps: Vec<Vec<Option<u16>>>,
    /// per set: whether it keys only part of the body (its bones fewer than nine tenths of the
    /// fullest set's: a posture's legs and spine, a gesture's arm)
    partial: Vec<bool>,
    by_name: HashMap<String, ClipId>,
}

impl CharAnims {
    /// Bind AnimSets to a skeleton by bone name. Later sets override clips of the same
    /// name in earlier ones (as AnimSets do in the original).
    pub fn new(skeleton: &SkeletonDef, sets: Vec<Arc<AnimFile>>) -> CharAnims {
        let index: HashMap<String, u16> =
            skeleton.bones.iter().enumerate().map(|(i, b)| (b.name.to_ascii_lowercase(), i as u16)).collect();
        let maps: Vec<Vec<Option<u16>>> = sets
            .iter()
            .map(|s| s.bones.iter().map(|b| index.get(&b.to_ascii_lowercase()).copied()).collect())
            .collect();
        let mut by_name = HashMap::new();
        for (si, s) in sets.iter().enumerate() {
            for (ci, c) in s.clips.iter().enumerate() {
                by_name.insert(c.name.to_ascii_lowercase(), ClipId { set: si as u16, clip: ci as u16 });
            }
        }
        let bound: Vec<usize> = maps.iter().map(|m| m.iter().filter(|j| j.is_some()).count()).collect();
        let most = bound.iter().copied().max().unwrap_or(0);
        let partial = bound.iter().map(|&n| n * 10 < most * 9).collect();
        CharAnims { sets, set_names: Vec::new(), maps, partial, by_name }
    }

    /// Whether the clip keys only part of the body: the joints it leaves keep the pose beneath
    /// it, as a clip on the original's stacks does (a scene's `MatineeStackNode`).
    pub fn partial(&self, id: ClipId) -> bool {
        self.partial.get(id.set as usize).copied().unwrap_or(false)
    }

    /// Its sets' names (their anim sets' paths, in its sets' order).
    pub fn with_names(mut self, names: Vec<String>) -> CharAnims {
        self.set_names = names;
        self
    }

    /// What the cooker found the notifies mark on its clips (`scene.clip_marks`): those of the
    /// set each clip plays from.
    pub fn marks(&self, scene: &dhcook::format::Scene) -> HashMap<ClipId, dhcook::format::ClipMarks> {
        let mut out = HashMap::new();
        for m in &scene.clip_marks {
            let Some(id) = self.find(&m.clip) else { continue };
            if self.set_names.get(id.set as usize).is_some_and(|n| *n == m.set) {
                out.insert(id, m.clone());
            }
        }
        out
    }

    /// How many sets it has.
    pub fn set_count(&self) -> usize {
        self.sets.len()
    }

    pub fn find(&self, name: &str) -> Option<ClipId> {
        self.by_name.get(&name.to_ascii_lowercase()).copied()
    }

    /// First of `names` that exists.
    pub fn first(&self, names: &[&str]) -> Option<ClipId> {
        names.iter().find_map(|n| self.find(n))
    }

    /// All of `names` that exist.
    pub fn all(&self, names: &[&str]) -> Vec<ClipId> {
        names.iter().filter_map(|n| self.find(n)).collect()
    }

    pub fn clip(&self, id: ClipId) -> &AnimClip {
        &self.sets[id.set as usize].clips[id.clip as usize]
    }

    /// Every clip's name, set by set.
    pub fn names(&self) -> Vec<String> {
        self.sets.iter().flat_map(|set| set.clips.iter()).map(|c| c.name.clone()).collect()
    }

    /// The first clip whose name starts with `prefix` and ends with `suffix` (any case), by its
    /// own name.
    pub fn find_like(&self, prefix: &str, suffix: &str) -> Option<String> {
        let (p, s) = (prefix.to_ascii_lowercase(), suffix.to_ascii_lowercase());
        self.sets.iter().flat_map(|set| set.clips.iter()).map(|c| &c.name).find(|n| {
            let l = n.to_ascii_lowercase();
            l.starts_with(&p) && l.ends_with(&s)
        }).cloned()
    }

    /// A bone's place at the clip's start (its own track's first key, in the file's units),
    /// e.g. a sync clip's `anchor_jnt`: where its partner stands.
    pub fn bone_start(&self, id: ClipId, bone: &str) -> Option<Vec3> {
        let set = &self.sets[id.set as usize];
        let b = set.bones.iter().position(|n| n.eq_ignore_ascii_case(bone))? as u16;
        set.clips[id.clip as usize].translations.iter().find(|t| t.bone == b).and_then(|t| t.values.first()).map(|v| Vec3::from(*v))
    }

    pub fn duration(&self, id: ClipId) -> f32 {
        self.clip(id).duration.max(1e-3)
    }

    /// Ground speed of the clip's root motion (m/s).
    pub fn root_speed(&self, id: ClipId) -> f32 {
        let c = self.clip(id);
        let m = Vec3::from(c.root_motion);
        Vec2::new(m.x, m.z).length().max(Vec2::new(m.x, m.y).length()) / c.duration.max(1e-3)
    }

    /// An additive clip's (`bIsAdditive`: each bone's difference from a reference pose) change
    /// to the joints it moves at time `t`, weighted, gathered into `out` (joint, rotation,
    /// translation).
    pub fn additive(&self, id: ClipId, t: f32, w: f32, out: &mut Vec<(usize, Quat, Vec3)>) {
        let c = self.clip(id);
        let map = &self.maps[id.set as usize];
        let f = (t.rem_euclid(c.duration.max(1e-3)) * c.rate).clamp(0.0, (c.frames.max(1) - 1) as f32);
        let slot = |j: usize, out: &mut Vec<(usize, Quat, Vec3)>| -> usize {
            match out.iter().position(|d| d.0 == j) {
                Some(i) => i,
                None => {
                    out.push((j, Quat::IDENTITY, Vec3::ZERO));
                    out.len() - 1
                }
            }
        };
        for tr in &c.rotations {
            let Some(Some(j)) = map.get(tr.bone as usize) else { continue };
            let (k, a) = key_at(&tr.frames, f);
            let q0 = Quat::from_array(tr.values[k]);
            let q = if a > 0.0 {
                let mut q1 = Quat::from_array(tr.values[k + 1]);
                if q0.dot(q1) < 0.0 {
                    q1 = -q1;
                }
                (q0 * (1.0 - a) + q1 * a).normalize()
            } else {
                q0.normalize()
            };
            // (a bone the clip leaves as it is changes nothing: most of an additive clip's tracks)
            if q.w.abs() > 0.999_999 {
                continue;
            }
            let i = slot(*j as usize, out);
            out[i].1 = Quat::IDENTITY.slerp(q, w) * out[i].1;
        }
        for tr in &c.translations {
            let Some(Some(j)) = map.get(tr.bone as usize) else { continue };
            let (k, a) = key_at(&tr.frames, f);
            let v0 = Vec3::from(tr.values[k]);
            let v = if a > 0.0 { v0.lerp(Vec3::from(tr.values[k + 1]), a) } else { v0 };
            if v.length_squared() < 1e-12 {
                continue;
            }
            let i = slot(*j as usize, out);
            out[i].2 += v * w;
        }
    }

    /// Where the clip's root bone is at `t` from where it is at rest: its place and its turn (about
    /// the vertical), ahead, up and to the right of the character. (None: it keeps still there.)
    pub fn root_at(&self, id: ClipId, t: f32) -> Option<(Vec3, f32)> {
        let c = self.clip(id);
        let f = (t * c.rate).clamp(0.0, (c.frames.max(1) - 1) as f32);
        let (rt, rr) = (&c.root_translation, &c.root_rotation);
        if rt.frames.is_empty() && rr.frames.is_empty() {
            return None;
        }
        let place = if rt.frames.is_empty() { Vec3::ZERO } else { key_vec(rt, f) - Vec3::from(rt.values[0]).with_x(0.0).with_z(0.0) };
        // (its turn from the clip's own start, whose heading is the character's)
        let turn = if rr.frames.is_empty() { 0.0 } else { yaw_of(key_quat(rr, f) * Quat::from_array(rr.values[0]).normalize().inverse()) };
        Some((place, turn))
    }

    /// The pose at `t`, with the root bone's own place and turn too: a scene's clip whose
    /// root moves the mesh about its character.
    fn sample_rooted(&self, id: ClipId, t: f32, rooted: bool, rot: &mut [Quat], trans: &mut [Vec3]) {
        self.sample(id, t, rot, trans);
        let c = self.clip(id);
        if !rooted || rot.is_empty() {
            return;
        }
        let f = (t * c.rate).clamp(0.0, (c.frames.max(1) - 1) as f32);
        if !c.root_rotation.frames.is_empty() {
            rot[0] = key_quat(&c.root_rotation, f);
        }
        if !c.root_translation.frames.is_empty() {
            trans[0] = key_vec(&c.root_translation, f);
        }
    }

    /// A joint's turn on the clip's first frame, if the clip animates it.
    pub fn first_turn(&self, id: ClipId, joint: usize) -> Option<Quat> {
        let map = &self.maps[id.set as usize];
        let tr = self.clip(id).rotations.iter().find(|tr| map.get(tr.bone as usize).copied().flatten().is_some_and(|j| j as usize == joint))?;
        tr.values.first().map(|q| Quat::from_array(*q).normalize())
    }

    /// Write the clip's pose at time `t` into the joints it animates.
    fn sample(&self, id: ClipId, t: f32, rot: &mut [Quat], trans: &mut [Vec3]) {
        let c = self.clip(id);
        let map = &self.maps[id.set as usize];
        let f = (t * c.rate).clamp(0.0, (c.frames.max(1) - 1) as f32);
        for tr in &c.rotations {
            let Some(Some(j)) = map.get(tr.bone as usize) else { continue };
            let Some(slot) = rot.get_mut(*j as usize) else { continue };
            let (k, a) = key_at(&tr.frames, f);
            let q0 = Quat::from_array(tr.values[k]);
            *slot = if a > 0.0 {
                let mut q1 = Quat::from_array(tr.values[k + 1]);
                if q0.dot(q1) < 0.0 {
                    q1 = -q1;
                }
                (q0 * (1.0 - a) + q1 * a).normalize()
            } else {
                q0.normalize()
            };
        }
        for tr in &c.translations {
            let Some(Some(j)) = map.get(tr.bone as usize) else { continue };
            let Some(slot) = trans.get_mut(*j as usize) else { continue };
            let (k, a) = key_at(&tr.frames, f);
            let v0 = Vec3::from(tr.values[k]);
            *slot = if a > 0.0 { v0.lerp(Vec3::from(tr.values[k + 1]), a) } else { v0 };
        }
    }
}

/// A channel's value at frame `f`.
fn key_quat(tr: &dhcook::format::KeyTrack<[f32; 4]>, f: f32) -> Quat {
    let (k, a) = key_at(&tr.frames, f);
    let q0 = Quat::from_array(tr.values[k]);
    if a <= 0.0 {
        return q0.normalize();
    }
    let mut q1 = Quat::from_array(tr.values[k + 1]);
    if q0.dot(q1) < 0.0 {
        q1 = -q1;
    }
    (q0 * (1.0 - a) + q1 * a).normalize()
}

fn key_vec(tr: &dhcook::format::KeyTrack<[f32; 3]>, f: f32) -> Vec3 {
    let (k, a) = key_at(&tr.frames, f);
    let v0 = Vec3::from(tr.values[k]);
    if a > 0.0 { v0.lerp(Vec3::from(tr.values[k + 1]), a) } else { v0 }
}

/// How far a rotation turns about the vertical.
fn yaw_of(q: Quat) -> f32 {
    q.to_euler(EulerRot::YXZ).0
}

/// Key index at or before frame `f`, and the blend towards the next key.
fn key_at(frames: &[u16], f: f32) -> (usize, f32) {
    let n = frames.len();
    if n <= 1 {
        return (0, 0.0);
    }
    let k = frames.partition_point(|&x| (x as f32) <= f).saturating_sub(1).min(n - 1);
    if k + 1 >= n {
        return (k, 0.0);
    }
    let (a, b) = (frames[k] as f32, frames[k + 1] as f32);
    (k, ((f - a) / (b - a).max(1e-6)).clamp(0.0, 1.0))
}

#[derive(Clone, Copy, Debug)]
pub struct Playing {
    pub clip: ClipId,
    pub t: f32,
    pub speed: f32,
    pub looping: bool,
    /// just started: notifies at time 0 still fire
    fresh: bool,
    /// loops weighted together with it at its phase (`clip` the heaviest, the group's master)
    pub mix: Option<LocoMix>,
    /// its root bone's own place and turn shown (a scene's clip)
    pub rooted: bool,
}

/// Loops played together at one phase, weighted (`ArkAnimNodeLocomotion`'s sync group): each
/// its clip, its weight and whether it plays backwards (the `_Revert` loops). The master's
/// phase (its time over its length) is every loop's, a backwards one's from its end.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LocoMix {
    pub loops: [Option<(ClipId, f32, bool)>; 4],
}

/// A rumble notify among a clip's sounds: this, then its place in `anim_rumbles`.
const RUMBLE_MARK: char = '\u{1}';

/// One clip at a time, crossfading from the previous one.
/// How loud and high a clip's sound `i` is.
fn sound_params(clip: &AnimClip, i: usize) -> SoundParams {
    clip.sound_mults.get(i).map_or_else(default, |&[volume, pitch]| SoundParams { volume, pitch })
}

#[derive(Default)]
pub struct Layer {
    pub cur: Option<Playing>,
    prev: Option<Playing>,
    /// beneath a clip keying only part of the body, the whole-body clip played before it (the
    /// joints it leaves keep this one's pose)
    under: Option<Playing>,
    fade: f32,
    fade_len: f32,
    weight: f32,
    target: f32,
    weight_rate: f32,
}

impl Layer {
    fn advance(&mut self, lib: &CharAnims, dt: f32, sounds: &mut Vec<(String, SoundParams)>) {
        let step = |p: &mut Playing| {
            let d = lib.duration(p.clip);
            p.t += dt * p.speed;
            p.t = if p.looping { p.t.rem_euclid(d) } else { p.t.clamp(0.0, d) };
        };
        if let Some(c) = &mut self.cur {
            let t0 = if c.fresh { -1.0 } else { c.t };
            c.fresh = false;
            step(c);
            // sound notifies the playhead crossed (forward playback, with wrap-around)
            let clip = lib.clip(c.clip);
            if !clip.sounds.is_empty() && c.speed > 0.0 && dt > 0.0 {
                let t1 = c.t;
                for (i, (t, ev)) in clip.sounds.iter().enumerate() {
                    let hit = if t1 >= t0 { *t > t0 && *t <= t1 } else { *t > t0 || *t <= t1 };
                    if hit {
                        sounds.push((ev.clone(), sound_params(clip, i)));
                    }
                }
            }
            // (and Corvo's clips' rumbles, `AnimNotify_Rumble`: marked among the sounds)
            if let Some(marks) = crate::rumble::MARKS.get().and_then(|m| m.get(&clip.name)).filter(|_| c.speed > 0.0 && dt > 0.0) {
                let t1 = c.t;
                for (t, i) in marks {
                    if if t1 >= t0 { *t > t0 && *t <= t1 } else { *t > t0 || *t <= t1 } {
                        sounds.push((format!("{RUMBLE_MARK}{i}"), default()));
                    }
                }
            }
        }
        if let Some(p) = &mut self.prev {
            step(p);
        }
        if let Some(u) = &mut self.under {
            step(u);
        }
        self.fade = (self.fade - dt).max(0.0);
        if self.fade <= 0.0 {
            self.prev = None;
        }
        if self.weight != self.target {
            let s = dt * self.weight_rate;
            self.weight = if self.weight < self.target { (self.weight + s).min(self.target) } else { (self.weight - s).max(self.target) };
        }
        if self.weight <= 0.0 && self.target <= 0.0 {
            self.cur = None;
            self.prev = None;
            self.under = None;
        }
    }

    fn play(&mut self, lib: &CharAnims, clip: ClipId, looping: bool, speed: f32, blend: f32) {
        // (a mix led by this clip crossfades into it alone)
        if let Some(c) = self.cur.as_mut().filter(|c| c.clip == clip && c.mix.is_none()) {
            c.speed = speed;
            c.looping = looping;
            return;
        }
        self.restart_over(lib, clip, looping, speed, blend);
    }

    /// Play a mix of loops at one phase (`master` its heaviest): kept in step from the loop or
    /// mix playing, else crossfaded into from its start.
    fn play_mix(&mut self, lib: &CharAnims, master: ClipId, mix: LocoMix, speed: f32, blend: f32) {
        if let Some(c) = &mut self.cur {
            let looped = c.mix.is_some() || mix.loops.iter().flatten().any(|l| l.0 == c.clip);
            if looped && c.looping {
                let phase = (c.t / lib.duration(c.clip)).clamp(0.0, 1.0);
                c.clip = master;
                c.t = phase * lib.duration(master);
                c.speed = speed;
                c.mix = Some(mix);
                return;
            }
        }
        self.restart_over(lib, master, true, speed, blend);
        if let Some(c) = &mut self.cur {
            c.mix = Some(mix);
        }
    }

    /// Like `restart`, but a clip keying part of the body plays over the whole-body clip
    /// before it.
    fn restart_over(&mut self, lib: &CharAnims, clip: ClipId, looping: bool, speed: f32, blend: f32) {
        self.under = if !lib.partial(clip) {
            None
        } else {
            match self.cur {
                Some(c) if !lib.partial(c.clip) => Some(c),
                _ => self.under,
            }
        };
        self.restart(clip, looping, speed, blend);
    }

    fn restart(&mut self, clip: ClipId, looping: bool, speed: f32, blend: f32) {
        self.prev = if blend > 0.0 { self.cur } else { None };
        self.fade_len = blend;
        self.fade = blend;
        self.cur = Some(Playing { clip, t: 0.0, speed, looping, fresh: true, mix: None, rooted: false });
    }

    fn finished(&self, lib: &CharAnims) -> bool {
        match self.cur {
            Some(c) => !c.looping && c.t >= lib.duration(c.clip) - 1e-3,
            None => true,
        }
    }
}

/// A clip stacked over the base (`Animator::stack`): where it is, how much it shows, and whether
/// its root bone's own place and turn show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stacked {
    pub clip: ClipId,
    pub t: f32,
    pub weight: f32,
    pub rooted: bool,
}

/// Plays clips on a rig (`joints` are the skeleton's joint entities).
#[derive(Component)]
pub struct Animator {
    pub lib: Arc<CharAnims>,
    joints: Vec<Entity>,
    parents: Vec<i32>,
    bind_rot: Vec<Quat>,
    bind_t: Vec<Vec3>,
    base: Layer,
    /// an upper-body layer over the base (masked by `upper_mask`: a character's actions from
    /// the spine up while its legs keep the base's locomotion)
    upper: Layer,
    /// a face layer over the body (a character's face clip for what its body does, held to the
    /// body's time: its expression), under the overlay (the eyelids' blink)
    face: Layer,
    overlay: Layer,
    /// Multiplies the playback rate (Bend Time).
    pub time_scale: f32,
    /// Skip posing (e.g. far away); the clock still runs.
    pub frozen: bool,
    rot: Vec<Quat>,
    trans: Vec<Vec3>,
    rot_a: Vec<Quat>,
    trans_a: Vec<Vec3>,
    rot_b: Vec<Quat>,
    trans_b: Vec<Vec3>,
    rot_c: Vec<Quat>,
    trans_c: Vec<Vec3>,
    /// play animation sound notifies (off for silent rigs)
    pub sounds: bool,
    pending: Vec<(String, SoundParams)>,
    /// additive clips laid over the pose each frame (an aim offset): clip, time, weight
    pub additive: Vec<(ClipId, f32, f32)>,
    /// a clip's pose laid on some joints alone (a hand's grip on its fingers): clip, time,
    /// joints
    pub masked: Option<(ClipId, f32, Arc<Vec<usize>>)>,
    /// a joint held at a turn of its own, whatever the clips do with it (a gun's mount in the hand)
    pub held_joint: Option<(usize, Quat)>,
    /// clips stacked over the base, in order, each on the joints it keys and as strongly as its
    /// weight has it (a scene's tracks on the original's `MatineeStackNode`: the Outsider's
    /// gestures and head bobs over his float). Set for a frame (whoever sets it does so each
    /// frame).
    pub stack: Vec<Stacked>,
    /// the last frame's, for the sounds their notifies make
    stacked: Vec<Stacked>,
    /// the joints the overlay layer may move (a branch's filter: the arms' left arm), else
    /// all its clip keys
    pub overlay_mask: Option<Arc<Vec<bool>>>,
    /// the joints the upper-body layer moves (`spine_0_jnt` and below it)
    pub upper_mask: Option<Arc<Vec<bool>>>,
    deltas: Vec<(usize, Quat, Vec3)>,
}

impl Animator {
    pub fn new(lib: Arc<CharAnims>, skeleton: &SkeletonDef, joints: Vec<Entity>) -> Animator {
        let bind_rot: Vec<Quat> = skeleton.bones.iter().map(|b| Quat::from_array(b.rotation).normalize()).collect();
        let bind_t: Vec<Vec3> = skeleton.bones.iter().map(|b| Vec3::from(b.translation)).collect();
        Animator {
            lib,
            joints,
            parents: skeleton.bones.iter().map(|b| b.parent).collect(),
            rot: bind_rot.clone(),
            trans: bind_t.clone(),
            rot_a: bind_rot.clone(),
            trans_a: bind_t.clone(),
            rot_b: bind_rot.clone(),
            trans_b: bind_t.clone(),
            rot_c: bind_rot.clone(),
            trans_c: bind_t.clone(),
            bind_rot,
            bind_t,
            base: Layer { weight: 1.0, target: 1.0, ..Default::default() },
            upper: Layer::default(),
            face: Layer::default(),
            overlay: Layer::default(),
            time_scale: 1.0,
            frozen: false,
            sounds: true,
            pending: Vec::new(),
            additive: Vec::new(),
            masked: None,
            held_joint: None,
            stack: Vec::new(),
            stacked: Vec::new(),
            overlay_mask: None,
            upper_mask: None,
            deltas: Vec::new(),
        }
    }

    /// Switch to `clip` (crossfading over `blend` seconds); keeps playing if it's current.
    pub fn play(&mut self, clip: ClipId, looping: bool, speed: f32, blend: f32) {
        let lib = self.lib.clone();
        self.base.play(&lib, clip, looping, speed, blend);
    }

    /// Play loops together at one phase (`master` the heaviest, its time advancing at `speed`),
    /// in step with the loop or mix playing (crossfading over `blend` seconds from anything
    /// else).
    pub fn play_mix(&mut self, master: ClipId, mix: LocoMix, speed: f32, blend: f32) {
        let lib = self.lib.clone();
        self.base.play_mix(&lib, master, mix, speed, blend);
    }

    /// Start `clip` from the beginning even if it's already playing.
    pub fn restart(&mut self, clip: ClipId, looping: bool, speed: f32, blend: f32) {
        let lib = self.lib.clone();
        self.base.restart_over(&lib, clip, looping, speed, blend);
    }

    /// The overlay layer's clip and its weight (for logs).
    pub fn overlay_state(&self) -> (Option<ClipId>, f32) {
        (self.overlay.cur.map(|c| c.clip), self.overlay.weight)
    }

    /// The overlay layer's clip and how far into it (while it's on).
    pub fn overlay_playing(&self) -> Option<Playing> {
        self.overlay.cur.filter(|_| self.overlay.target > 0.0)
    }

    /// What the base layer plays.
    pub fn current(&self) -> Option<Playing> {
        self.base.cur
    }

    /// Seek the current clip (seconds).
    pub fn seek(&mut self, t: f32) {
        if let Some(c) = &mut self.base.cur {
            c.t = t;
            // (what its notifies sound before there isn't heard)
            c.fresh &= t < 0.05;
        }
    }

    /// The current clip's root bone moves the mesh about the character (a scene's clip).
    pub fn root_shown(&mut self, on: bool) {
        if let Some(c) = &mut self.base.cur {
            c.rooted = on;
        }
    }

    /// The current one-shot clip has reached its end.
    pub fn finished(&self) -> bool {
        self.base.finished(&self.lib)
    }

    /// Play `clip` on the overlay layer, fading the layer in.
    pub fn play_overlay(&mut self, clip: ClipId, looping: bool, speed: f32, blend: f32) {
        let lib = self.lib.clone();
        self.overlay.play(&lib, clip, looping, speed, blend);
        self.overlay_in(blend);
    }

    pub fn restart_overlay(&mut self, clip: ClipId, looping: bool, speed: f32, blend: f32) {
        self.overlay.restart(clip, looping, speed, blend);
        self.overlay_in(blend);
    }

    fn overlay_in(&mut self, blend: f32) {
        self.overlay.target = 1.0;
        self.overlay.weight_rate = 1.0 / blend.max(0.01);
        if self.overlay.weight <= 0.0 {
            // fresh start: no crossfade from a stale clip
            self.overlay.prev = None;
        }
    }

    /// Fade the overlay layer out.
    pub fn stop_overlay(&mut self, blend: f32) {
        self.overlay.target = 0.0;
        self.overlay.weight_rate = 1.0 / blend.max(0.01);
    }

    pub fn overlay_finished(&self) -> bool {
        self.overlay.finished(&self.lib)
    }

    /// Move the overlay layer's clip to `t` (s): kept in step with the body's.
    pub fn seek_overlay(&mut self, t: f32) {
        if let Some(c) = &mut self.overlay.cur {
            c.t = t;
        }
    }

    /// How far into its clip the overlay layer is (s).
    pub fn overlay_time(&self) -> Option<f32> {
        self.overlay.cur.map(|c| c.t)
    }

    /// Play `clip` on the upper-body layer from its start, fading the layer in.
    pub fn restart_upper(&mut self, clip: ClipId, looping: bool, speed: f32, blend: f32) {
        self.upper.restart(clip, looping, speed, blend);
        self.upper.target = 1.0;
        self.upper.weight_rate = 1.0 / blend.max(0.01);
        if self.upper.weight <= 0.0 {
            self.upper.prev = None;
        }
    }

    /// The face's clip at its time (held to the body's), fading in over `blend` s; `None` fades
    /// it out.
    pub fn set_face(&mut self, face: Option<(ClipId, f32)>, blend: f32) {
        match face {
            Some((clip, t)) => {
                if self.face.cur.is_none_or(|c| c.clip != clip) {
                    self.face.restart(clip, false, 0.0, blend);
                    if self.face.weight <= 0.0 {
                        self.face.prev = None;
                    }
                }
                self.face.target = 1.0;
                self.face.weight_rate = 1.0 / blend.max(0.01);
                if let Some(c) = &mut self.face.cur {
                    c.t = t.clamp(0.0, self.lib.duration(clip));
                }
            }
            None => {
                self.face.target = 0.0;
                self.face.weight_rate = 1.0 / blend.max(0.01);
            }
        }
    }

    /// The face layer's clip (while it's on).
    pub fn face_clip(&self) -> Option<ClipId> {
        self.face.cur.filter(|_| self.face.target > 0.0).map(|c| c.clip)
    }

    /// Fade the upper-body layer out.
    pub fn stop_upper(&mut self, blend: f32) {
        self.upper.target = 0.0;
        self.upper.weight_rate = 1.0 / blend.max(0.01);
    }

    /// The upper-body layer plays (fading in or held).
    pub fn upper_on(&self) -> bool {
        self.upper.target > 0.0 && self.upper.cur.is_some()
    }

    pub fn upper_finished(&self) -> bool {
        self.upper.finished(&self.lib)
    }

    /// What the upper-body layer plays (while it's on).
    pub fn upper_clip(&self) -> Option<ClipId> {
        self.upper.cur.filter(|_| self.upper.target > 0.0).map(|c| c.clip)
    }

    /// The upper-body layer's clip and how far into it (while it's on).
    pub fn upper_playing(&self) -> Option<Playing> {
        self.upper.cur.filter(|_| self.upper.target > 0.0)
    }

    pub fn overlay_is(&self, clip: Option<ClipId>) -> bool {
        clip.is_some() && self.overlay.target > 0.0 && self.overlay.cur.map(|c| c.clip) == clip
    }

    /// Joint `j` relative to the skeleton root (current pose).
    pub fn model(&self, j: usize) -> Transform {
        let mut q = Quat::IDENTITY;
        let mut t = Vec3::ZERO;
        let mut i = j as i32;
        // accumulate from the joint up to the root: x_parent = R_i * x + T_i
        while i >= 0 && (i as usize) < self.rot.len() {
            let r = self.rot[i as usize];
            t = r * t + self.trans[i as usize];
            q = r * q;
            i = self.parents[i as usize];
            if i as usize >= self.rot.len() {
                break;
            }
        }
        Transform::from_translation(t).with_rotation(q)
    }

    /// Joint `j` relative to the skeleton root with additive changes on some joints (each's
    /// rotation after the pose's, its translation added: UE3's additive blending).
    pub fn model_with(&self, j: usize, deltas: &[(usize, Quat, Vec3)]) -> Transform {
        let mut q = Quat::IDENTITY;
        let mut t = Vec3::ZERO;
        let mut i = j as i32;
        while i >= 0 && (i as usize) < self.rot.len() {
            let (mut r, mut tr) = (self.rot[i as usize], self.trans[i as usize]);
            if let Some(d) = deltas.iter().find(|d| d.0 == i as usize) {
                r = d.1 * r;
                tr += d.2;
            }
            t = r * t + tr;
            q = r * q;
            i = self.parents[i as usize];
            if i as usize >= self.rot.len() {
                break;
            }
        }
        Transform::from_translation(t).with_rotation(q)
    }

    /// Joint `j` relative to the skeleton root in the bind pose.
    pub fn bind_model(&self, j: usize) -> Transform {
        let mut q = Quat::IDENTITY;
        let mut t = Vec3::ZERO;
        let mut i = j as i32;
        while i >= 0 && (i as usize) < self.bind_rot.len() {
            let r = self.bind_rot[i as usize];
            t = r * t + self.bind_t[i as usize];
            q = r * q;
            i = self.parents[i as usize];
        }
        Transform::from_translation(t).with_rotation(q)
    }

    fn advance(&mut self, dt: f32) {
        let lib = self.lib.clone();
        let mut pending = std::mem::take(&mut self.pending);
        pending.clear();
        self.base.advance(&lib, dt, &mut pending);
        let mut up = Vec::new();
        self.upper.advance(&lib, dt, &mut up);
        if self.upper.weight > 0.5 {
            pending.extend(up);
        }
        // (the face's clip is held to its body's time: `set_face`; it has no notifies)
        let mut fc = Vec::new();
        self.face.advance(&lib, 0.0, &mut fc);
        // the overlay's notifies only while it's audible
        let mut ov = Vec::new();
        self.overlay.advance(&lib, dt, &mut ov);
        if self.overlay.weight > 0.5 {
            pending.extend(ov);
        }
        self.pending = pending;
    }

    /// The sounds the stacked clips' notifies make as they are passed (one that shows more than
    /// half), as the base's.
    fn stack_sounds(&mut self) {
        for &Stacked { clip, t, .. } in self.stack.iter().filter(|s| s.weight > 0.5) {
            let was = self.stacked.iter().find(|s| s.clip == clip).map_or(if t < 0.1 { -1.0 } else { t }, |s| s.t);
            let clip = self.lib.clip(clip);
            for (i, (at, ev)) in clip.sounds.iter().enumerate() {
                if if t >= was { *at > was && *at <= t } else { *at <= t } {
                    self.pending.push((ev.clone(), sound_params(clip, i)));
                }
            }
        }
        self.stacked.clone_from(&self.stack);
    }

    fn pose(&mut self) {
        self.rot.copy_from_slice(&self.bind_rot);
        self.trans.copy_from_slice(&self.bind_t);
        if std::env::var_os("DH_BIND_POSE").is_some() {
            return;
        }
        // (beneath a clip keying part of the body, the whole-body one before it)
        if let Some(u) = self.base.under {
            sample_playing(&self.lib, &u, (&self.bind_rot, &self.bind_t), (&mut self.rot, &mut self.trans), (&mut self.rot_c, &mut self.trans_c));
        }
        for li in 0..4 {
            // (the scene's stacked clips over the base, beneath the upper body's)
            if li == 1 {
                for &Stacked { clip, t, weight: w, rooted } in &self.stack {
                    if w >= 0.999 {
                        self.lib.sample_rooted(clip, t, rooted, &mut self.rot, &mut self.trans);
                    } else {
                        self.rot_a.copy_from_slice(&self.rot);
                        self.trans_a.copy_from_slice(&self.trans);
                        self.lib.sample_rooted(clip, t, rooted, &mut self.rot_a, &mut self.trans_a);
                        let (ra, ta) = (std::mem::take(&mut self.rot_a), std::mem::take(&mut self.trans_a));
                        mix(&mut self.rot, &mut self.trans, &ra, &ta, w);
                        self.rot_a = ra;
                        self.trans_a = ta;
                    }
                }
            }
            let layer = match li {
                0 => &self.base,
                1 => &self.upper,
                2 => &self.face,
                _ => &self.overlay,
            };
            let Some(cur) = layer.cur else { continue };
            let weight = if li == 0 { 1.0 } else { smooth(layer.weight) };
            if weight <= 0.0 {
                continue;
            }
            let prev = layer.prev;
            let wprev = smooth((layer.fade / layer.fade_len.max(1e-4)).clamp(0.0, 1.0));
            sample_playing(&self.lib, &cur, (&self.rot, &self.trans), (&mut self.rot_a, &mut self.trans_a), (&mut self.rot_c, &mut self.trans_c));
            if let Some(p) = prev {
                sample_playing(&self.lib, &p, (&self.rot, &self.trans), (&mut self.rot_b, &mut self.trans_b), (&mut self.rot_c, &mut self.trans_c));
                mix(&mut self.rot_a, &mut self.trans_a, &self.rot_b, &self.trans_b, wprev);
            }
            // (the layer's branch filter: the joints outside it keep the pose beneath)
            let mask = match li {
                1 => self.upper_mask.as_ref(),
                3 => self.overlay_mask.as_ref(),
                _ => None,
            };
            if let Some(mask) = mask {
                for (i, on) in mask.iter().enumerate().take(self.rot_a.len()) {
                    if !on {
                        self.rot_a[i] = self.rot[i];
                        self.trans_a[i] = self.trans[i];
                    }
                }
            }
            if weight >= 1.0 {
                self.rot.copy_from_slice(&self.rot_a);
                self.trans.copy_from_slice(&self.trans_a);
            } else {
                let (ra, ta) = (std::mem::take(&mut self.rot_a), std::mem::take(&mut self.trans_a));
                mix(&mut self.rot, &mut self.trans, &ra, &ta, weight);
                self.rot_a = ra;
                self.trans_a = ta;
            }
        }
    }
}

/// A playing clip's pose over `base` (the joints it doesn't key keep it) into `out`: a mix's
/// loops each at the master's phase, weighted together (`scratch` for each after the first).
fn sample_playing(lib: &CharAnims, p: &Playing, base: (&[Quat], &[Vec3]), out: (&mut [Quat], &mut [Vec3]), scratch: (&mut [Quat], &mut [Vec3])) {
    let (rot, trans) = out;
    let (srot, strans) = scratch;
    rot.copy_from_slice(base.0);
    trans.copy_from_slice(base.1);
    let Some(m) = p.mix else {
        lib.sample_rooted(p.clip, p.t, p.rooted, rot, trans);
        return;
    };
    let phase = (p.t / lib.duration(p.clip)).clamp(0.0, 1.0);
    let mut total = 0.0;
    for &(c, w, back) in m.loops.iter().flatten() {
        if w <= 1e-4 {
            continue;
        }
        let len = lib.duration(c);
        let t = if back { (1.0 - phase) * len } else { phase * len };
        if total <= 0.0 {
            lib.sample(c, t, rot, trans);
        } else {
            srot.copy_from_slice(base.0);
            strans.copy_from_slice(base.1);
            lib.sample(c, t, srot, strans);
            mix(rot, trans, srot, strans, w / (total + w));
        }
        total += w;
    }
    if total <= 0.0 {
        lib.sample(p.clip, p.t, rot, trans);
    }
}

fn smooth(w: f32) -> f32 {
    let w = w.clamp(0.0, 1.0);
    w * w * (3.0 - 2.0 * w)
}

/// `a = lerp(a, b, w)` per joint (normalized quaternion lerp).
fn mix(rot: &mut [Quat], trans: &mut [Vec3], rot_b: &[Quat], trans_b: &[Vec3], w: f32) {
    if w <= 0.0 {
        return;
    }
    for i in 0..rot.len() {
        let a = rot[i];
        let mut b = rot_b[i];
        if a.dot(b) < 0.0 {
            b = -b;
        }
        rot[i] = (a * (1.0 - w) + b * w).normalize();
        trans[i] = trans[i].lerp(trans_b[i], w);
    }
}

fn pose_animators(
    time: Res<Time>,
    mut animators: Query<(Entity, &mut Animator, &GlobalTransform)>,
    mut transforms: Query<&mut Transform, Without<Animator>>,
    mut sounds: MessageWriter<crate::audio::PostEvent>,
) {
    let dt = time.delta_secs();
    for (e, mut a, gt) in &mut animators {
        let scale = a.time_scale;
        a.advance(dt * scale);
        a.stack_sounds();
        if a.sounds {
            for (ev, params) in &a.pending {
                if let Some(i) = ev.strip_prefix(RUMBLE_MARK) {
                    crate::rumble::play_anim(i.parse().unwrap_or(usize::MAX));
                    continue;
                }
                sounds.write(crate::audio::PostEvent::named(ev, Some(gt.translation())).from_object(e).at(*params));
            }
        }
        if a.frozen {
            a.stack.clear();
            continue;
        }
        a.pose();
        a.stack.clear();
        let a = a.into_inner();
        // a pose on some joints alone (their rotations)
        if let Some((clip, t, joints)) = a.masked.clone() {
            a.rot_a.copy_from_slice(&a.rot);
            a.trans_a.copy_from_slice(&a.trans);
            a.lib.sample(clip, t, &mut a.rot_a, &mut a.trans_a);
            for &j in joints.iter() {
                if j < a.rot.len() {
                    a.rot[j] = a.rot_a[j];
                }
            }
        }
        if let Some((j, q)) = a.held_joint.filter(|h| h.0 < a.rot.len()) {
            a.rot[j] = q;
        }
        // the additive layer (UE3's additive blending: each joint's rotation after the pose's,
        // its translation added)
        if !a.additive.is_empty() {
            a.deltas.clear();
            for &(clip, t, w) in &a.additive {
                if w > 1e-3 {
                    a.lib.additive(clip, t, w, &mut a.deltas);
                }
            }
            // (UE3's `FBoneAtom::Accumulate`: the delta after the pose, `Delta * Base`, undoing
            // its making as `Target * Ref^-1`; the cooker's axis swap keeps products' order)
            for &(j, q, t) in &a.deltas {
                if j < a.rot.len() {
                    a.rot[j] = q * a.rot[j];
                    a.trans[j] += t;
                }
            }
        }
        for (i, &e) in a.joints.iter().enumerate() {
            if let Ok(mut t) = transforms.get_mut(e) {
                if t.rotation != a.rot[i] || t.translation != a.trans[i] {
                    t.rotation = a.rot[i];
                    t.translation = a.trans[i];
                }
            }
        }
    }
}
