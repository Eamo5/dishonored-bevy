//! The main menu's downloadable content (`UI_MainMenu`'s `m_DLC_screen` at the stage's middle,
//! `DLCManagementScreen` / `DLCManagementList`): its texture, its title on the library's brush,
//! both it and the list turned -3 degrees, and an `m_DLC_item` a pack (its name in capitals,
//! `$TitleFont` 25; the chosen one `over`, 20 along and a little nearer), 48 high and 5 apart.
//! The texture slides in from 150 to the left and the rows from 20 to the right over 0.25 s.
//! (The original's list manages what is installed; here choosing a pack goes into it.)

use crate::flash::{Clip, Ease, FlashClip, MovieTimelines, PropsTo};
use crate::menu::{Menu, MenuItem};
use crate::GameState;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

pub struct DlcScreenPlugin;

impl Plugin for DlcScreenPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, draw.after(crate::menu::MenuSet).run_if(in_state(GameState::InGame)));
    }
}

#[derive(Component)]
struct DlcRoot;

const MOVIE: &str = "MainMenu";
/// Its code among the menu's screens (`Menu::front_page`).
pub const CODE: u8 = 17;
const TURN: f32 = -3.0;
const LIST_AT: Vec2 = Vec2::new(640.0 - 509.4, 360.0 - 178.6);
const ROW_PITCH: f32 = 53.0;
const OVER_X: f32 = 20.0;

#[allow(clippy::too_many_arguments)]
fn draw(
    mut commands: Commands,
    menu: Res<Menu>,
    mut timelines: ResMut<MovieTimelines>,
    fonts: Res<crate::ui_fonts::UiFonts>,
    data: Res<crate::gamedata::Data>,
    window: Query<&Window, With<PrimaryWindow>>,
    roots: Query<Entity, With<DlcRoot>>,
    mut shown: Local<Option<(usize, Vec<String>, UVec2)>>,
    (mut ui, mut images): (ResMut<crate::ui_images::UiImages>, ResMut<Assets<Image>>),
) {
    let Ok(w) = window.single() else { return };
    let key = menu.front_page().filter(|p| p.0 == CODE).map(|p| (menu.selected(), p.1, UVec2::new(w.width() as u32, w.height() as u32)));
    if key == *shown {
        return;
    }
    let opening = shown.is_none();
    *shown = key.clone();
    for e in &roots {
        commands.entity(e).try_despawn();
    }
    let (Some((sel, labels, _)), Some(tl)) = (key, timelines.get(MOVIE)) else { return };
    let ms = crate::hud::MovieSpace::of(w);
    let (s, off) = (ms.s, ms.off);
    let to = PropsTo::default;
    let root = commands.spawn((DlcRoot, Node { position_type: PositionType::Absolute, width: percent(100), height: percent(100), ..default() }, GlobalZIndex(55), Pickable::IGNORE, DespawnOnExit(GameState::InGame))).id();
    let node = |p: Vec2| Node { position_type: PositionType::Absolute, left: Val::Px(off.x + p.x * s), top: Val::Px(off.y + p.y * s), ..default() };
    if let Some(c) = Clip::export(&tl, "m_DLC_screen") {
        let mut fc = FlashClip::new(MOVIE, tl.clone(), c).real();
        fc.scale = s;
        fc.set_visible("_loading_mc", false);
        fc.set_visible("_list_mc.maskContent", false);
        for turned in ["_title_mc", "_list_mc"] {
            fc.set(turned, to().rotation(TURN));
        }
        if let Some(p) = fc.props("_texture_mc").filter(|_| opening) {
            fc.set("_texture_mc", to().x(p.x - 150.0).alpha(0.0));
            fc.tween("_texture_mc", p.into(), 0.25, Ease::StrongOut);
        }
        commands.spawn((fc, node(Vec2::new(640.0, 360.0)), Pickable::IGNORE, ChildOf(root)));
    }
    let title = data.text("DisGFxMoviePlayerMainMenu_Texts", "t_DownloadableContent_Caps").to_uppercase();
    let font = TextFont { font: fonts.title.clone().into(), font_size: bevy::text::FontSize::Px(38.0 * s), ..default() };
    crate::missionscreen::text_box(&mut commands, root, s, off, Vec2::new(442.9, 101.1), Vec2::new(690.0, 49.4), TURN, title, font, crate::missionscreen::DARK, true);
    let along = Vec2::from_angle(TURN.to_radians());
    for (i, name) in labels.iter().enumerate() {
        let on = i == sel;
        let y = 24.0 + ROW_PITCH * i as f32;
        let at = LIST_AT + along.rotate(Vec2::new(if on { OVER_X } else { 0.0 }, y));
        if let Some(c) = Clip::export(&tl, "m_DLC_item") {
            let mut fc = FlashClip::new(MOVIE, tl.clone(), c).real().with_texts();
            fc.scale = s;
            // (its brush one of three)
            fc.goto_frame("_bkgd_mc.mc", i % 3 + 1, false);
            fc.set_text("txt_mc.name_txt", name.to_uppercase());
            fc.set_text("txt_mc.size_txt", "");
            if on {
                fc.goto("", "over", true);
            }
            let near = if on { crate::flash::depth_scale(-150.0) } else { 1.0 };
            fc.set("", to().rotation(TURN).scale(near));
            if opening {
                let from = along * OVER_X;
                fc.set("", to().x(from.x).y(from.y).alpha(0.0));
                fc.tween("", to().x(0.0).y(0.0).alpha(1.0), 0.25, Ease::StrongOut);
            }
            commands.spawn((fc, node(at), Pickable::IGNORE, ChildOf(root)));
        }
        let mid = LIST_AT + along.rotate(Vec2::new(440.0, y));
        commands.spawn((MenuItem(i), Button, Node { width: Val::Px(880.0 * s), height: Val::Px(48.0 * s), ..node(mid - Vec2::new(440.0, 24.0)) }, UiTransform { rotation: Rot2::degrees(TURN), ..default() }, ChildOf(root)));
    }
    if let Some(lib) = timelines.get("lib") {
        use crate::helpbar::{Btn, Entry};
        let base = "DisGFxMoviePlayerBase_Texts";
        let entries = [Entry::new(Btn::A, data.text(base, "t_Validate")), Entry::new(Btn::B, data.text(base, "t_Back"))];
        crate::helpbar::spawn(&mut commands, root, lib, s, off + crate::helpbar::END * s, &entries, &mut ui, &mut images, !opening);
    }
}
