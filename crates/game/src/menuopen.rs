//! How the main menu's screens come and go (`StartScreen.PlayOpenAnimation`, `Close`;
//! `MainMenu.PlayOpenAnimation`, `Close`, `Anim`; `LogoMainMenu.Open`, `SplattersMainMenu.Open`).
//! The title fades in over 0.45 s, its logo over 0.85 s, and out over 0.25 s. The main menu's
//! logo swings in from 450% in 0.2 s, its five lines drop onto it one by one (0.25 s each, 75 ms
//! apart), then its brush (at 0.15 s) and its letters (0.35 s) land from 250%; the compass's
//! wheels close in from 150% and 250%; the splatters fly in from outside, 50 ms apart; Corvo's
//! portrait slides in from 350 to the right; and at 0.18 s the button bar follows, each button
//! landing from 250%. From then on the whole of it sways, seen in perspective (`_xrotation`,
//! `_yrotation`: to -5 and 3 degrees, to 2 and 2, 3.5 s each). It leaves as it came: the portrait
//! and splatters to the right, all of it sinking and fading over 0.35 s.

use crate::flash::{depth_scale, Ease, FlashClip, Props, PropsTo};
use bevy::prelude::*;

/// When the button bar opens (`_itvlOpen`), a button after another, how long each takes, and
/// when the bar is open (`OnOpened`: the compass turns, the downloadable content's button shows).
pub const BAR_AT: f32 = 0.18;
pub const BUTTON_EVERY: f32 = 0.05;
pub const BUTTON_SECS: f32 = 0.35;
pub const BAR_OPEN: f32 = BAR_AT + 0.4;
const SWAY: f32 = 3.5;

/// A tween to come: when, whose, from where (else from as it is), to where, how long.
pub struct Step {
    at: f32,
    path: String,
    from: Option<PropsTo>,
    to: PropsTo,
    secs: f32,
    ease: Ease,
}

fn to() -> PropsTo {
    PropsTo::default()
}

/// The steps due by `t` seconds begun.
pub fn run(steps: &mut Vec<Step>, t: f32, fc: &mut FlashClip) {
    steps.retain(|s| {
        if s.at > t {
            return true;
        }
        if let Some(from) = s.from {
            fc.set(&s.path, from);
        }
        fc.tween(&s.path, s.to, s.secs, s.ease);
        false
    });
}

/// The title screen's (`m_StartScreen`).
pub fn start(fc: &mut FlashClip) -> Vec<Step> {
    fc.set("_logo_mc", to().alpha(0.0));
    vec![Step { at: 0.0, path: "_logo_mc".into(), from: None, to: to().alpha(1.0), secs: 0.85, ease: Ease::StrongOut }]
}

/// Further from the middle than it is by so much (from outside, whichever side it is on).
fn outside(v: f32, by: f32) -> f32 {
    if v < 0.0 {
        v - by
    } else {
        v + by
    }
}

/// A clip's place at a depth (`_z`): nearer or further about the stage's middle, `parent` from it.
fn deep(p: Props, parent: Vec2, z: f32) -> Props {
    let k = depth_scale(z);
    Props { x: (p.x + parent.x) * k - parent.x, y: (p.y + parent.y) * k - parent.y, xscale: p.xscale * k, yscale: p.yscale * k, ..p }
}

/// The main menu's (`m_MainMenu`), everything put where it comes from.
pub fn main_menu(fc: &mut FlashClip) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut add = |fc: &mut FlashClip, at: f32, path: &str, from: PropsTo, p: Props, secs: f32, ease: Ease| {
        fc.set(path, from);
        steps.push(Step { at, path: path.into(), from: None, to: p.into(), secs, ease });
    };
    // the logo, its lines, its brush, its letters and their glow
    if let Some(p) = fc.props("_logo_mc") {
        let mid = Vec2::new(p.x, p.y);
        add(fc, 0.0, "_logo_mc", to().x(p.x - 150.0).rotation(-25.0).scale(4.5).alpha(0.0), p, 0.2, Ease::StrongOut);
        for i in 0..5 {
            let path = format!("_logo_mc.line{i}_mc");
            if let Some(l) = fc.props(&path) {
                let l = deep(l, mid, 1000.0);
                add(fc, 0.075 * i as f32, &path, PropsTo::from(l).scale(3.5).alpha(0.0).y(outside(l.y, 150.0)), l, 0.25, Ease::StrongOut);
            }
        }
        for (path, z, at) in [("_logo_mc._bkgd_mc", 350.0, 0.15), ("_logo_mc._logo_mc", -650.0, 0.35)] {
            if let Some(l) = fc.props(path) {
                let l = deep(l, mid, z);
                let turn = if at < 0.2 { 10.0 } else { l.rotation };
                add(fc, at, path, PropsTo::from(l).scale(2.5).alpha(0.0).rotation(turn), l, 0.2, Ease::StrongOut);
            }
        }
        if let Some(l) = fc.props("_logo_mc._logoGlow_mc") {
            add(fc, 0.35, "_logo_mc._logoGlow_mc", to().alpha(0.0), l, 0.2, Ease::StrongOut);
        }
    }
    // the compass's wheels
    for (i, scale, secs, ease) in [(0, 1.5, 0.35, Ease::BackOut), (1, 1.5, 0.35, Ease::BackOut), (2, 2.5, 0.25, Ease::StrongOut)] {
        let path = format!("_compass_mc.compass{i}_mc");
        if let Some(p) = fc.props(&path) {
            add(fc, 0.0, &path, to().scale(scale).alpha(0.0), p, secs, ease);
        }
    }
    // the splatters
    for i in 0..8 {
        let path = format!("_splatters_mc.splatter{i}_mc");
        let Some(p) = fc.props(&path) else { break };
        let p = Props { alpha: 1.0, ..p };
        let from = to().scale(0.3).alpha(0.0).x(outside(p.x, 250.0)).y(outside(p.y, 550.0)).rotation(p.rotation - 50.0);
        add(fc, 0.01 + 0.05 * i as f32, &path, from, p, 0.35, Ease::StrongInOut);
    }
    // Corvo
    if let Some(p) = fc.props("_corvo_mc") {
        add(fc, 0.0, "_corvo_mc", to().x(p.x + 350.0).rotation(5.0), p, 0.3, Ease::StrongInOut);
    }
    run(&mut steps, 0.0, fc);
    steps
}

/// The main menu going (`MainMenu.Close`, `SplattersMainMenu.Close`): its parts that slide away.
pub fn close(fc: &mut FlashClip) {
    if let Some(p) = fc.props("_corvo_mc") {
        fc.tween("_corvo_mc", to().x(p.x + 350.0).alpha(0.0), 0.3, Ease::StrongOut);
    }
    for i in 0..8 {
        let path = format!("_splatters_mc.splatter{i}_mc");
        let Some(p) = fc.props(&path) else { break };
        fc.tween(&path, to().x(p.x + 350.0).alpha(0.0), 0.25, Ease::StrongOut);
    }
}

/// How the main menu is turned `t` seconds after it opened (degrees about its axes across and
/// down), and how far below its place: rising from where its closing left it (`again`) until the
/// bar opens, then swaying.
pub fn sway(t: f32, again: bool) -> (Vec2, f32) {
    let shut = Vec2::new(-10.0, -15.0);
    if t < BAR_AT {
        let k = if again { 1.0 - Ease::StrongOut.at(t / 0.85) } else { 0.0 };
        return (shut * k, 50.0 * k);
    }
    let u = (t - BAR_AT) / SWAY;
    let ends = [Vec2::new(-5.0, 3.0), Vec2::new(2.0, 2.0)];
    let n = u as usize;
    let from = if n == 0 { Vec2::ZERO } else { ends[(n - 1) % 2] };
    (from.lerp(ends[n % 2], Ease::StrongOut.at(u.fract())), 0.0)
}

/// A button's size and alpha as it lands (`PlayOpenButtonAnim`), `i`th in the bar.
pub fn button(t: f32, i: usize) -> (f32, f32) {
    let k = (t - BAR_AT - BUTTON_EVERY * i as f32) / BUTTON_SECS;
    if k <= 0.0 {
        return (2.5, 0.0);
    }
    let e = Ease::BackInOut.at(k);
    (2.5 - 1.5 * e, e.clamp(0.0, 1.0))
}

/// A screen going: its root, faded out over its time, sinking so many units as it goes.
#[derive(Component)]
pub struct Leaving {
    pub t: f32,
    pub secs: f32,
    pub sink: f32,
}

/// ... and a part of it: its alpha as the screen was closed.
#[derive(Component)]
pub struct LeavingPart(pub f32);

#[allow(clippy::type_complexity)]
pub fn leave(
    mut commands: Commands,
    time: Res<Time<Real>>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut roots: Query<(Entity, &mut Leaving, &mut Node, Option<&Children>)>,
    mut parts: Query<(&LeavingPart, Option<&mut FlashClip>, Option<&mut TextColor>)>,
) {
    let Ok(w) = window.single() else { return };
    let s = (w.width() / 1280.0).min(w.height() / 720.0).max(0.01);
    for (e, mut l, mut n, children) in &mut roots {
        l.t += time.delta_secs();
        if l.t >= l.secs {
            commands.entity(e).try_despawn();
            continue;
        }
        let k = Ease::StrongOut.at(l.t / l.secs);
        n.top = Val::Px(l.sink * s * k);
        for c in children.into_iter().flat_map(|c| c.iter()) {
            let Ok((p, fc, col)) = parts.get_mut(c) else { continue };
            if let Some(mut fc) = fc {
                fc.alpha = p.0 * (1.0 - k);
            }
            if let Some(mut col) = col {
                col.0.set_alpha(p.0 * (1.0 - k));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It rises to its place, then sways from end to end without a jump.
    #[test]
    fn sways_without_a_jump() {
        assert_eq!(sway(0.0, true), (Vec2::new(-10.0, -15.0), 50.0));
        assert_eq!(sway(0.0, false), (Vec2::ZERO, 0.0));
        let near = |a: Vec2, b: Vec2| a.distance(b) < 0.01;
        for n in 1..5 {
            let t = BAR_AT + SWAY * n as f32;
            assert!(near(sway(t - 1e-3, false).0, sway(t + 1e-4, false).0), "{n}");
        }
        assert!(near(sway(BAR_AT + SWAY - 1e-3, false).0, Vec2::new(-5.0, 3.0)));
    }

    /// Each button lands after the one before it, at its own size.
    #[test]
    fn buttons_land_in_turn() {
        assert_eq!(button(BAR_AT, 0), (2.5, 0.0));
        assert!(button(BAR_AT + 0.2, 0).0 < button(BAR_AT + 0.2, 2).0);
        let (size, alpha) = button(BAR_AT + 2.0, 6);
        assert!((size - 1.0).abs() < 1e-4 && alpha == 1.0);
    }
}
