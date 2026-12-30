//! The menus' dark torn edges (`_common.Vignette`: the movies' `m_Vignette`, attached at the
//! stage's middle over all they show). It opens grown to 110% and unseen, to its size and whole
//! over 0.25 s (`Open`); half a second on its edges flicker between 100% and 95% every 0.1 s
//! (`Anim`); a change of screen flashes it white (`PlayFlash`). All `Strong.easeOut`, in real
//! time. (Ours: it is stretched to a window of another shape than the stage's.)

use crate::flash::{Clip, Ease, FlashClip, MovieTimelines, PropsTo};
use crate::GameState;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use std::collections::HashMap;

pub struct VignettePlugin;

impl Plugin for VignettePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<VignetteFlash>()
            .add_systems(Update, overlay.after(crate::menu::MenuSet).run_if(in_state(GameState::InGame)))
            .add_systems(PostUpdate, animate.before(crate::flash::PlayClips));
    }
}

/// A movie's vignette (its clip placed over the whole window): the movie, by which it is known
/// to be open still when its screen is drawn anew.
#[derive(Component)]
pub struct Vignette(pub &'static str);

/// Asked to flash (`TransitionHandler.TransitionTo`: `vignette_mc.PlayFlash`).
#[derive(Resource, Default)]
pub struct VignetteFlash(pub bool);

const OPEN: f32 = 0.25;
const OPEN_SCALE: f32 = 1.1;
/// `_openDuration`, `_animDuration`, `_minAlpha`
const FLICKER_AFTER: f32 = 0.5;
const FLICKER: f32 = 0.1;
const FLICKER_ALPHA: f32 = 0.95;

/// How far open it is, its size and its edges' alpha, so long after it was opened.
fn look(age: f32) -> (f32, f32, f32) {
    let k = Ease::StrongOut.at(age / OPEN);
    let t = (age - FLICKER_AFTER) / FLICKER;
    let edge = if t < 0.0 {
        1.0
    } else {
        let e = Ease::StrongOut.at(t.fract()) * (1.0 - FLICKER_ALPHA);
        if t as u32 % 2 == 0 {
            1.0 - e
        } else {
            FLICKER_ALPHA + e
        }
    };
    (k, OPEN_SCALE + (1.0 - OPEN_SCALE) * k, edge)
}

#[derive(Component)]
struct Overlay;

/// The vignette of the screen that is up, of those whose systems don't draw their own: the main
/// menu's, a story pack's, the pause menu's, the mission's statistics', the store's.
fn overlay(
    mut commands: Commands,
    menu: Res<crate::menu::Menu>,
    store: Res<crate::store::Store>,
    stats: Query<(), With<crate::mission::StatsScreen>>,
    mut timelines: ResMut<MovieTimelines>,
    up: Query<Entity, With<Overlay>>,
    mut shown: Local<Option<(&'static str, i32)>>,
) {
    let want = if !stats.is_empty() {
        Some(("MissionStats", 61))
    } else if store.open.is_some() {
        Some(("Shop", 81))
    } else {
        menu.vignette().map(|m| (m, 56))
    };
    if want == *shown && (want.is_none() || !up.is_empty()) {
        return;
    }
    *shown = want;
    for e in &up {
        commands.entity(e).try_despawn();
    }
    let Some((movie, z)) = want else { return };
    let Some(tl) = timelines.get(movie) else { return };
    let Some(c) = Clip::export(&tl, "m_Vignette") else { return };
    commands.spawn((Overlay, Vignette(movie), FlashClip::new(movie, tl, c).real(), Node { position_type: PositionType::Absolute, ..default() }, GlobalZIndex(z), Pickable::IGNORE, DespawnOnExit(GameState::InGame)));
}

fn animate(
    time: Res<Time<Real>>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut flash: ResMut<VignetteFlash>,
    mut ages: Local<HashMap<&'static str, (f32, f32)>>,
    mut q: Query<(&Vignette, &mut FlashClip, &mut Node)>,
) {
    let flashing = std::mem::take(&mut flash.bypass_change_detection().0);
    let Ok(w) = window.single() else { return };
    let now = time.elapsed_secs();
    let s = (w.width() / 1280.0).min(w.height() / 720.0).max(0.01);
    for (v, mut fc, mut node) in &mut q {
        // (since when, and last seen)
        let a = ages.entry(v.0).or_insert((now, now));
        if now - a.1 > 0.3 {
            a.0 = now;
        }
        a.1 = now;
        let (open, scale, edge) = look(now - a.0);
        fc.scale = s;
        fc.alpha = open;
        fc.m = [w.width() / 1280.0 / s * scale, 0.0, 0.0, w.height() / 720.0 / s * scale, 0.0, 0.0];
        fc.set("_vignette_mc", PropsTo::default().alpha(edge));
        if flashing {
            fc.goto("_vignette_mc", "flash", true);
        }
        let (left, top) = (Val::Px(w.width() * 0.5), Val::Px(w.height() * 0.5));
        if node.left != left || node.top != top {
            node.left = left;
            node.top = top;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It opens from 110% and unseen, then its edges flicker between whole and 95%.
    #[test]
    fn opens_then_flickers() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        assert_eq!(look(0.0), (0.0, 1.1, 1.0));
        let (open, scale, edge) = look(0.4);
        assert!(near(open, 1.0) && near(scale, 1.0) && near(edge, 1.0));
        assert!(near(look(0.599).2, 0.95));
        assert!(near(look(0.699).2, 1.0));
    }
}
