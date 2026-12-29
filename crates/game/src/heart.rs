//! The Heart: held in the left hand it beats faster as Corvo nears (and faces) runes and bone
//! charms (`DisTweaks_Heart`: 20° directness, 40 m reach, 0.25-4 beats a second); used on a
//! person, a rat or nowhere in particular it whispers its secrets, the original
//! `Dlg_HeartGadget` lines chosen by the target's story group and the campaign's progress.

use crate::audio::PostEvent;
use crate::gamedata::Data;
use crate::interact::{Pickup, PickupKind};
use crate::npc::Npc;
use crate::player::PlayerCamera;
use crate::powers::{Power, Powers};
use crate::GameState;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions};
use dhcook::format::ConvGraph;
use std::collections::HashMap;

pub struct HeartPlugin;

impl Plugin for HeartPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Heart>()
            .add_systems(Update, (beat, whisper).run_if(in_state(GameState::InGame)));
    }
}

#[derive(Resource, Default)]
pub struct Heart {
    /// seconds to the next beat (put away: `m_fUnequippedHeartBeatsFrequency`)
    next_beat: f32,
    /// its pulse's rate (`m_fMinPulseRate` to `m_fMaxPulseRate`): its beating clip's pace
    pub rate: f32,
    /// the beats its clip passed (`DisNotify_Heartbeat`'s `m_Index`), not yet heard
    pub beats: Vec<u8>,
    /// how strongly it calls (0..1), for the HUD and the glow
    pub pulse: f32,
    /// sequential branches' progress (node -> next output)
    seq: HashMap<u32, usize>,
    cooldown: f32,
    /// within reach of a rune or charm (its hint given), and the hints given
    near_target: bool,
    hints_shown: u32,
    /// in hand as last seen (its equip and unequip sounds)
    held: bool,
    /// a whisper's voice still speaking (s): its murmur stops as it ends
    whisper_left: f32,
}

/// Unreal units to metres.
const UU: f32 = 0.01;
/// Seconds between the Heart's beats put away (`m_fUnequippedHeartBeatsFrequency`).
const UNEQUIPPED_BEATS: f32 = 3.5;

fn beat(
    time: Res<Time>,
    powers: Res<Powers>,
    mut heart: ResMut<Heart>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    pickups: Query<(&Pickup, &Transform)>,
    mut sfx: MessageWriter<PostEvent>,
    (stats, mut msgs, data): (Res<crate::gameplay::PlayerStats>, ResMut<crate::gameplay::HudMessages>, Res<crate::gamedata::Data>),
    switches: Res<crate::kismet::ScriptSwitches>,
) {
    let dt = time.delta_secs();
    heart.cooldown = (heart.cooldown - dt).max(0.0);
    // taken up and put away: its own sounds (`m_pEquipSoundEvent`: `Heart_Gadget_Equipped`;
    // `m_pUnequipSoundEvent`: `Heart_Gadget_Unequipped`, its beats fading); before, only the wheel's
    let held = powers.selected == Power::Heart;
    if held != heart.held {
        heart.held = held;
        sfx.write(PostEvent::named(if held { "Heart_Gadget_Equipped" } else { "Heart_Gadget_Unequipped" }, None));
    }
    // a whisper over: its murmur's loop stopped and the world's sound brought back up (the second
    // of its `m_FlavorSoundEvents`, `Snd_UI_Heart_Whisper_Stop`; before, the first's loop, and its
    // hush on everything else, went on for good)
    if heart.whisper_left > 0.0 {
        heart.whisper_left -= dt;
        if heart.whisper_left <= 0.0 {
            sfx.write(PostEvent::named("Snd_UI_Heart_Whisper_Stop", None));
        }
    }
    heart.pulse = (heart.pulse - dt * 2.0).max(0.0);
    let Ok(cg) = cam.single() else { return };
    let eye = cg.translation();
    let fwd = cg.forward().as_vec3();
    let reach = 4000.0 * UU;
    if powers.selected != Power::Heart {
        heart.beats.clear();
        // a rune or charm within the Heart's reach, the Heart not in hand: the pawn's
        // `m_HeartTargetTutorialMessage`, once per approach (`m_TutorialHeartTargetDistanceBuffer`
        // beyond the reach to leave it) and `m_TutorialHeartTargetShowCount` times at most
        if !Power::Heart.owned(&stats) {
            return;
        }
        let nearest = pickups.iter().filter(|(p, _)| matches!(p.kind, PickupKind::Rune | PickupKind::BoneCharm | PickupKind::CorruptedCharm)).map(|(_, t)| t.translation.distance(eye)).reduce(f32::min);
        if std::env::var("DH_HEART_LOG").is_ok() {
            info!("heart: nearest target {nearest:?}, near {}, hints {}", heart.near_target, heart.hints_shown);
        }
        let buffer = data.pawn("m_TutorialHeartTargetDistanceBuffer", 100.0) * UU;
        let cap = data.pawn("m_TutorialHeartTargetShowCount", 350.0) as u32;
        // (put away, it still beats now and then while one is in reach: `m_bUnequippedHeartBeats`,
        // every `m_fUnequippedHeartBeatsFrequency`, 3.5 s, our reading of it as a period)
        if nearest.is_some_and(|d| d < reach) {
            heart.next_beat -= dt;
            if heart.next_beat <= 0.0 {
                heart.next_beat = UNEQUIPPED_BEATS;
                crate::rumble::play("heart.unequipped");
                sfx.write(PostEvent::named("Heart_Gadget_Beat_1", None));
            }
        } else {
            heart.next_beat = 0.0;
        }
        match nearest {
            Some(d) if d < reach && !heart.near_target => {
                heart.near_target = true;
                if heart.hints_shown < cap && !switches.0.systemic_off && switches.0.trackers_off & 1 << crate::tutorials::TRACK_HEART == 0 {
                    heart.hints_shown += 1;
                    msgs.tutorial_cycling(data.pawn_text("m_HeartTargetTutorialMessage", "Rune or Bone Charm nearby. Equip the Heart."), 10.0);
                }
            }
            Some(d) if d < reach + buffer => {}
            _ => heart.near_target = false,
        }
        return;
    }
    heart.near_target = true;
    // the closest rune or charm, and whether Corvo faces it
    let mut best: Option<(f32, bool)> = None;
    for (p, t) in &pickups {
        if !matches!(p.kind, PickupKind::Rune | PickupKind::BoneCharm | PickupKind::CorruptedCharm) {
            continue;
        }
        let to = t.translation - eye;
        let d = to.length();
        if d > reach {
            continue;
        }
        let facing = to.normalize_or_zero().dot(fwd) > 20f32.to_radians().cos();
        if best.is_none_or(|b| d < b.0) {
            best = Some((d, facing));
        }
    }
    let (rate, facing) = match best {
        Some((d, facing)) => {
            let near = 1.0 - d / reach;
            if facing {
                (0.6 + (4.0 - 0.6) * near * near, true)
            } else {
                (0.25 + 0.75 * near, false)
            }
        }
        None => (0.25, false),
    };
    heart.rate = rate;
    // (each beat its clip passed, with its sound and rumble: `m_Heartbeats`' `m_pSoundEvent`,
    // `m_pRumbleWaveform`)
    for i in std::mem::take(&mut heart.beats) {
        crate::rumble::play(if i == 0 { "heart.beat.0" } else { "heart.beat.1" });
        sfx.write(PostEvent::named(if i == 0 { "Heart_Gadget_Beat_1" } else { "Heart_Gadget_Beat_2" }, None));
        heart.pulse = if facing { 1.0 } else { 0.4 };
    }
}

/// Walk a dialogue graph from a node to a line.
fn pick(g: &ConvGraph, node: i32, group: &str, flags: &dyn Fn(&str) -> bool, seq: &mut HashMap<u32, usize>, depth: u32) -> Option<u32> {
    if node < 0 || depth > 32 {
        return None;
    }
    let n = g.nodes.get(node as usize)?;
    match n.class.as_str() {
        "Blurb" => Some(node as u32),
        "SequentialBranch" => {
            let k = seq.entry(node as u32).or_insert(0);
            let i = (*k).min(n.outputs.len().saturating_sub(1));
            *k = if *k + 1 >= n.outputs.len() { if n.looping { 0 } else { n.outputs.len().saturating_sub(1) } } else { *k + 1 };
            pick(g, *n.outputs.get(i)?, group, flags, seq, depth + 1)
        }
        "RandomBranch" => {
            let total: f32 = n.weights.iter().sum();
            let mut r = rand::random::<f32>() * total.max(1e-3);
            let mut i = 0;
            for (k, w) in n.weights.iter().enumerate() {
                if r < *w {
                    i = k;
                    break;
                }
                r -= w;
                i = k;
            }
            pick(g, *n.outputs.get(i).or(n.outputs.first())?, group, flags, seq, depth + 1)
        }
        "SpeakerInStoryGroup" => {
            // the branch of the target's group, or the last ("anyone else")
            let i = n.groups.iter().position(|(gname, _)| !gname.is_empty() && gname.eq_ignore_ascii_case(group)).unwrap_or(n.outputs.len().saturating_sub(1));
            pick(g, *n.outputs.get(i)?, group, flags, seq, depth + 1)
        }
        // (unset on to the next check, set this one's words: a chain through the places Corvo may
        // be, ending in what the Heart says anywhere, as every tree's conditions give their
        // negative way first)
        "CheckStoryFlag" => {
            let i = flags(&n.flag) as usize;
            pick(g, *n.outputs.get(i).or(n.outputs.first())?, group, flags, seq, depth + 1)
        }
        // hooks and anything else: the first output that leads somewhere
        _ => n.outputs.iter().find_map(|o| pick(g, *o, group, flags, seq, depth + 1)),
    }
}

#[allow(clippy::too_many_arguments)]
fn whisper(
    bind: Res<crate::bindings::Bindings>,
    cursor: Single<&CursorOptions>,
    scripted: Option<Res<crate::script::Scripted>>,
    powers: Res<Powers>,
    data: Res<Data>,
    vm: Option<Res<crate::kismet::Vm>>,
    mut heart: ResMut<Heart>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    npcs: Query<(&Npc, &Transform)>,
    (mut sfx, mut subs): (MessageWriter<PostEvent>, MessageWriter<crate::barks::Subtitle>),
    (rats, krusts): (Query<&GlobalTransform, With<crate::swarm::Rat>>, Query<&GlobalTransform, With<crate::krust::Krust>>),
) {
    let grabbed = cursor.grab_mode != CursorGrabMode::None || scripted.is_some();
    if powers.selected != Power::Heart || !grabbed || !bind.just_pressed(crate::bindings::Act::Secondary) || heart.cooldown > 0.0 {
        return;
    }
    let g = &data.0.heart;
    let Ok(cg) = cam.single() else { return };
    let eye = cg.translation();
    let fwd = cg.forward().as_vec3();
    // aimed at someone? (the original reaches 250 m; a person must be in view)
    let target = npcs
        .iter()
        .filter(|(n, t)| !n.is_down() && (t.translation - eye).length() < 60.0)
        .map(|(n, t)| (n, (t.translation + Vec3::Y * 0.5 - eye).normalize_or_zero().dot(fwd)))
        .filter(|(_, c)| *c > 0.985)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(n, _)| n);
    let flags = |f: &str| vm.as_ref().is_some_and(|v| v.flag(f));
    // (else a rat or a River Krust aimed at: the targeted hook's first two ways, its rats' lines
    // and its Krusts', `m_ValidAmbientTargetTypes`; before, they had the place's lines)
    let aimed = |at: Vec3| at.distance(eye) < 60.0 && (at - eye).normalize_or_zero().dot(fwd) > 0.985;
    let creature = if target.is_some() {
        None
    } else if rats.iter().any(|t| aimed(t.translation() + Vec3::Y * 0.1)) {
        Some(0usize)
    } else if krusts.iter().any(|t| aimed(t.translation() + Vec3::Y * 0.3)) {
        Some(1)
    } else {
        None
    };
    let (hook, out, group) = match (target, creature) {
        (Some(n), _) => ("HEART_TARGET_WHISPER", 2usize, n.story_group.clone()),
        (None, Some(k)) => ("HEART_TARGET_WHISPER", k, String::new()),
        (None, None) => ("HEART_WORLD_AMBIENT_WHISPER", 0, String::new()),
    };
    let Some(&h) = g.hooks.get(hook) else { return };
    let start = g.nodes[h as usize].outputs.get(out).or(g.nodes[h as usize].outputs.first()).copied().unwrap_or(-1);
    let mut seq = std::mem::take(&mut heart.seq);
    let line = pick(g, start, &group, &flags, &mut seq, 0);
    heart.seq = seq;
    let Some(line) = line else { return };
    let n = &g.nodes[line as usize];
    info!("heart: {} ({group}): {}", if group.is_empty() && creature.is_none() { "world" } else { "target" }, n.text);
    sfx.write(PostEvent::named("Snd_UI_Heart_Whisper", None));
    if !n.event.is_empty() {
        sfx.write(PostEvent::named(&n.event, None));
    }
    // (its words as long as its voice, as a line's)
    let secs = crate::audio::event_length(&n.event).map(|l| l + 0.25).unwrap_or((2.0 + n.text.len() as f32 * 0.06).min(9.0));
    subs.write(crate::barks::Subtitle::heard(n.text.clone(), secs));
    heart.cooldown = secs.min(4.0);
    heart.whisper_left = secs;
    heart.pulse = 1.0;
}

#[cfg(test)]
mod whisper_tests {
    use super::*;
    use dhcook::format::{ConvGraph, ConvNode};

    /// What it whispers of a place goes by the mission's flag: each check unset leads on to the
    /// next, and past them all to what it says anywhere.
    #[test]
    fn the_heart_speaks_of_the_place_whose_flag_is_set() {
        let blurb = |t: &str| ConvNode { class: "Blurb".into(), text: t.into(), ..Default::default() };
        let check = |flag: &str, outputs: Vec<i32>| ConvNode { class: "CheckStoryFlag".into(), flag: flag.into(), outputs, ..Default::default() };
        let g = ConvGraph { nodes: vec![check("distillery", vec![1, 2]), check("tower", vec![4, 3]), blurb("hound kills hound"), blurb("the Lord Regent resides here"), blurb("a great age ending")], ..Default::default() };
        let said = |set: &str| pick(&g, 0, "", &|f: &str| f == set, &mut Default::default(), 0).map(|i| g.nodes[i as usize].text.clone()).unwrap();
        assert_eq!(said("distillery"), "hound kills hound");
        assert_eq!(said("tower"), "the Lord Regent resides here");
        assert_eq!(said(""), "a great age ending");
    }
}
