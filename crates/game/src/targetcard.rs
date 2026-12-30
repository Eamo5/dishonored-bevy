//! The HUD's target card (the HUD movie's `hud_tgt`, class `TargetNotification`, disassembled) at
//! the top right: a target's portrait in its red cross and frame, what became of them ("TARGET
//! ASSASSINATED" in capitals over three copies in its colour, "NEUTRALIZED", "RESCUED", "SPARED"),
//! and the target's name in dark letters on a pale plate, each letter falling into place. Its
//! sound (`UI_H_target*`) plays; it stays `m_fTargetNotificationDuration` (5 s) once open. It
//! waits its turn among the objectives' popups (`objnotify.rs`), as the game keeps one queue.

use crate::flash::{Clip, Ease, FlashClip, MovieTimelines, PropsTo, IDENTITY};
use crate::GameState;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use rand::Rng;

pub struct TargetCardPlugin;

impl Plugin for TargetCardPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Card>()
            .add_systems(OnEnter(GameState::InGame), |mut c: ResMut<Card>| *c = Card::default())
            .add_systems(Update, show_card.after(crate::objnotify::play_popup).run_if(in_state(GameState::InGame)));
    }
}

const MOVIE: &str = "HUD";
/// `targetNotification_mc` on the stage
const AT: Vec2 = Vec2::new(1184.0, 54.0);
const DURATION: f32 = 5.0;
/// `Open`'s and `Close`'s own time (the intervals to `OnOpened` and `OnClosed`)
const TURN: f32 = 1.0;
/// between two letters of the name, the last first
const LETTER: f32 = 0.025;
/// the middle parts of the name's plate, one every so far
const PLATE: f32 = 50.0;

/// (`t_targetAssassinated` .. `t_targetSpared`), their colours and sounds
const TEXTS: [&str; 4] = ["t_targetAssassinated", "t_targetNeutralized", "t_targetRescued", "t_targetSpared"];
const WORDS: [&str; 4] = ["Target assassinated", "Target neutralized", "Target rescued", "Target spared"];
const COLORS: [u32; 4] = [8524821, 6575694, 4936975, 6575694];
const SOUNDS: [&str; 4] = ["UI_H_targetAssassinated", "UI_H_targetNeutralized", "UI_H_targetRescued", "UI_H_targetNeutralized"];

/// A target's fate to show: its name, its portrait, and which of the four.
#[derive(Clone, Debug)]
pub struct Fate {
    pub name: String,
    pub portrait: String,
    pub kind: u8,
}

#[derive(Resource, Default)]
pub struct Card {
    pub next: Option<Fate>,
    /// the card up: its clip, how long, the name's letters still to come
    up: Option<(Entity, f32, usize)>,
}

impl Card {
    /// `_opened`: until it has gone again.
    pub fn busy(&self) -> bool {
        self.next.is_some() || self.up.is_some()
    }
}

const LETTERS: &str = "_targetName_mc.txt_mc._targetNameLetters_mc";
const PLATES: &str = "_targetName_mc.bkgd_mc.bkgd";

/// `SetNotification`, `CreateTargetName` and `Open`: the clip as it starts, and its letters.
fn build(fc: &mut FlashClip, fate: &Fate, portrait: Option<(Handle<Image>, Vec2)>, words: &str) -> usize {
    let k = fate.kind.min(3) as usize;
    let at = |x: f32| [1.0, 0.0, 0.0, 1.0, x, 0.0];
    fc.load_image("_portrait_mc.img_mc", portrait);
    for p in ["animPortrait_mc", "stroke0_mc", "stroke1_mc"] {
        fc.goto_frame(&format!("_portrait_mc.{p}"), k + 1, false);
    }
    fc.set_text("_targetName_mc.txt_mc.txt", "");
    for i in 0..3 {
        fc.set_text(&format!("_notification_mc.txtShadow{i}_mc.txt"), format!("<font color=\"#{:06x}\">{words}</font>", COLORS[k]));
    }
    fc.set_text("_notification_mc.txt_mc.txt", words);
    // the name, letter by letter, ending at the field's right
    fc.create_empty("_targetName_mc.txt_mc", "_targetNameLetters_mc", IDENTITY);
    let mut x = 0.0;
    let mut end = 0.0;
    let letters: Vec<char> = fate.name.to_uppercase().chars().collect();
    for (i, c) in letters.iter().enumerate() {
        let name = format!("l{i}");
        fc.attach(LETTERS, "hud_tgt_nameLetter", &name, at(x));
        let txt = format!("{LETTERS}.{name}.txt");
        fc.set_text(&txt, c.to_string());
        fc.wrap.insert(txt.clone(), false);
        fc.set(&format!("{LETTERS}.{name}"), PropsTo::default().alpha(0.0));
        let w = fc.text_width(&txt).unwrap_or(0.0);
        end = x + w;
        x += w - 4.0 + 1.0;
    }
    fc.set(LETTERS, PropsTo::default().x(-end));
    // its plate: a left end, as many middles as it takes, a right end
    fc.create_empty("_targetName_mc.bkgd_mc", "bkgd", IDENTITY);
    fc.attach(PLATES, "hud_tgt_nameCart_pL", "left_mc", IDENTITY);
    fc.attach(PLATES, "hud_tgt_nameCart_pR", "right_mc", IDENTITY);
    let width = |fc: &FlashClip, p: &str| fc.size(&format!("{PLATES}.{p}")).map_or(0.0, |s| s.x);
    let (left, right) = (width(fc, "left_mc"), width(fc, "right_mc"));
    let n = ((end - right - left + 150.0) / PLATE).floor().max(1.0) as usize;
    for i in 0..n {
        fc.attach(PLATES, "hud_tgt_nameCart_pM", &format!("part{i}"), at(left + i as f32 * PLATE));
    }
    let r = left + n as f32 * PLATE;
    fc.set(&format!("{PLATES}.right_mc"), PropsTo::default().x(r));
    fc.set(PLATES, PropsTo::default().x(-(r + right)));
    fc.set_mask(PLATES, "_targetName_mc.bkgd_mc.mask_mc");
    // `Open`
    fc.alpha = 0.0;
    fc.tween("", PropsTo::default().alpha(1.0), 0.25, Ease::StrongOut);
    for p in ["_portrait_mc.animPortrait_mc.anim_mc", "_portrait_mc", "_targetName_mc", "_targetName_mc.bkgd_mc.mask_mc", "_notification_mc", ""] {
        fc.goto(p, "open", true);
    }
    letters.len()
}

/// `OpenLetterName`: a letter of the name falls into its place.
fn open_letter(fc: &mut FlashClip, i: usize) {
    let l = format!("{LETTERS}.l{i}");
    fc.set(&l, PropsTo::default().y(-20.0).rotation(-25.0).scale(3.2).alpha(1.0));
    fc.tween(&l, PropsTo::default().alpha(1.0).y(0.0).scale(1.0).rotation(0.0), 0.45, Ease::BackInOut);
    fc.goto(&format!("{l}.mask_mc"), &format!("open{}", rand::rng().random_range(1..=3)), true);
}

#[allow(clippy::too_many_arguments)]
fn show_card(
    mut commands: Commands,
    time: Res<Time>,
    window: Query<&Window, With<PrimaryWindow>>,
    hud: Query<Entity, With<crate::hud::HudRoot>>,
    data: Option<Res<crate::gamedata::Data>>,
    hidden: Res<crate::menu::HudHidden>,
    mut card: ResMut<Card>,
    mut timelines: ResMut<MovieTimelines>,
    (mut ui, mut images): (ResMut<crate::ui_images::UiImages>, ResMut<Assets<Image>>),
    mut clips: Query<(&mut FlashClip, &mut Node, &mut Visibility)>,
    mut sounds: MessageWriter<crate::audio::PostEvent>,
) {
    let Ok(w) = window.single() else { return };
    // (`targetNotification_mc` at the safe area's top right: `hud::MovieSpace`)
    let ms = crate::hud::MovieSpace::of(w);
    let p = ms.px(AT + ms.objectives_shift());
    if card.up.is_none() {
        let Some(fate) = card.next.take() else { return };
        let (Ok(h), Some(tl)) = (hud.single(), timelines.get(MOVIE)) else { return };
        let Some(c) = Clip::export(&tl, "hud_tgt") else { return };
        let k = fate.kind.min(3) as usize;
        let words = data.as_ref().map(|d| d.text("DisGFxMoviePlayerHUD_Texts", TEXTS[k])).filter(|t| !t.is_empty()).unwrap_or_else(|| WORDS[k].into()).to_uppercase();
        let portrait = (!fate.portrait.is_empty()).then(|| ui.file(&mut images, "portraits", &fate.portrait)).flatten();
        let mut fc = FlashClip::new(MOVIE, tl, c).with_texts();
        let letters = build(&mut fc, &fate, portrait, &words);
        fc.scale = ms.s;
        sounds.write(crate::audio::PostEvent::named(SOUNDS[k], None));
        let e = commands.spawn((fc, Node { position_type: PositionType::Absolute, left: Val::Px(p.x), top: Val::Px(p.y), ..default() }, GlobalZIndex(4), Pickable::IGNORE, ChildOf(h))).id();
        card.up = Some((e, 0.0, letters));
        return;
    }
    let Some((e, t, left)) = card.up.as_mut() else { return };
    let Ok((mut fc, mut node, mut vis)) = clips.get_mut(*e) else {
        card.up = None;
        return;
    };
    *vis = hidden.over_scenes();
    let was = *t;
    *t += time.delta_secs();
    fc.scale = ms.s;
    node.left = Val::Px(p.x);
    node.top = Val::Px(p.y);
    let all = fc.clip.child(LETTERS).map_or(0, |c| c.names().len());
    while *left > 0 && *t >= (all - *left) as f32 * LETTER {
        *left -= 1;
        open_letter(&mut fc, *left);
    }
    let close = TURN + DURATION;
    if was < close && *t >= close {
        fc.tween("", PropsTo::default().alpha(0.0), 0.25, Ease::StrongOut);
        fc.goto("", "close", true);
    }
    if *t >= close + TURN {
        commands.entity(*e).try_despawn();
        card.up = None;
    }
}
