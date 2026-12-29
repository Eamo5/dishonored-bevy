//! The black stripes over what is seen beyond the menus' stage (the Global movie's
//! `g_BlackStripes`, as roshan's r614/blink research decoded `SetStripes` and its switch): while
//! a screen whose player draws them (`m_bDrawBlackStripesWhileActive`: the main and pause menus,
//! the journal, a note, a store, the mission statistics) is up on a screen wider or narrower than
//! 16:9, the empty space either side of the 1280x720 stage is black; the menus are pillarboxed
//! or letterboxed, not drawn over the game.
//!
//! And the HUD movie's own over a cinematic (`blackStripes_mc`, 70 stage units top and bottom, each
//! out to the window's edge: `BlackStripes.SetStripesPosition`), while the scripts' cinematic mode
//! is on (`SeqAct_ToggleCinematicMode`, but with `m_bHideLetterbox`) or a choice is put to Corvo (its
//! state's `m_bUseLetterboxing`), fading in and out over a quarter of a second (`Open`, `Close`:
//! `Strong.easeOut`).

use crate::GameState;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

pub struct StripesPlugin;

impl Plugin for StripesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn).add_systems(Update, (stripes, letterbox).run_if(in_state(GameState::InGame))).add_systems(OnExit(GameState::InGame), |mut q: Query<&mut Visibility, With<Bar>>| q.iter_mut().for_each(|mut v| *v = Visibility::Hidden));
    }
}

/// The cinematic's: 0 the upper, 1 the lower.
#[derive(Component)]
struct Bar(u8);

/// How long they take to come and go (s).
const BAR_FADE: f32 = 0.25;

fn letterbox(
    time: Res<Time<Real>>,
    window: Query<&Window, With<PrimaryWindow>>,
    cine: Res<crate::script_world::Cinematic>,
    choice: Res<crate::choice::Choice>,
    mut q: Query<(&Bar, &mut Node, &mut BackgroundColor, &mut Visibility)>,
    // (up or not, from what, for how long)
    mut st: Local<(bool, f32, f32)>,
) {
    let Ok(w) = window.single() else { return };
    let want = cine.striped() || choice.pending.is_some();
    let shown = |st: &(bool, f32, f32)| {
        let x = 1.0 - (st.2 / BAR_FADE).min(1.0);
        let k = 1.0 - x.powi(5);
        st.1 + ((st.0 as u8 as f32) - st.1) * k
    };
    if want != st.0 {
        *st = (want, shown(&st), 0.0);
    }
    st.2 += time.delta_secs();
    let alpha = shown(&st);
    let ms = crate::hud::MovieSpace::of(w);
    let h = crate::hud::STRIPE_H * ms.s + ms.off.y;
    for (b, mut n, mut c, mut v) in &mut q {
        let vis = if alpha > 0.0 { Visibility::Inherited } else { Visibility::Hidden };
        if *v != vis {
            *v = vis;
        }
        if alpha <= 0.0 {
            continue;
        }
        let want = Color::BLACK.with_alpha(alpha);
        if c.0 != want {
            c.0 = want;
        }
        let top = Val::Px(if b.0 == 0 { 0.0 } else { w.height() - h });
        if n.top != top || n.height != Val::Px(h) || n.width != Val::Px(w.width()) {
            (n.top, n.height, n.width, n.left) = (top, Val::Px(h), Val::Px(w.width()), Val::Px(0.0));
        }
    }
}

/// A stripe: 0 left or top, 1 right or bottom.
#[derive(Component)]
struct Stripe(u8);

fn spawn(mut commands: Commands) {
    for k in 0..2 {
        // (under the HUD, over what fades the picture)
        commands.spawn((Bar(k), Node { position_type: PositionType::Absolute, ..default() }, BackgroundColor(Color::BLACK), GlobalZIndex(-1), Visibility::Hidden, Pickable::IGNORE));
        commands.spawn((Stripe(k), Node { position_type: PositionType::Absolute, ..default() }, BackgroundColor(Color::BLACK), GlobalZIndex(89), Visibility::Hidden, Pickable::IGNORE));
    }
}

#[allow(clippy::too_many_arguments)]
fn stripes(
    window: Query<&Window, With<PrimaryWindow>>,
    menu: Res<crate::menu::Menu>,
    journal: Res<crate::journal::Journal>,
    note: Res<crate::notescreen::NoteScreen>,
    store: Res<crate::store::Store>,
    mission_end: Option<Res<crate::mission::MissionEnd>>,
    mut q: Query<(&Stripe, &mut Node, &mut Visibility)>,
) {
    let Ok(w) = window.single() else { return };
    let ms = crate::hud::MovieSpace::of(w);
    let up = menu.open.is_some() || journal.open || note.open.is_some() || store.open.is_some() || mission_end.is_some();
    // (the empty space either side: across on a wide screen, up and down on a narrow one)
    let wide = ms.off.x >= 0.5;
    let narrow = ms.off.y >= 0.5;
    let show = up && (wide || narrow);
    for (s, mut n, mut v) in &mut q {
        let want = if show { Visibility::Inherited } else { Visibility::Hidden };
        if *v != want {
            *v = want;
        }
        if !show {
            continue;
        }
        let (size, far) = (Vec2::new(w.width(), w.height()), s.0 == 1);
        let (left, top, width, height) = if wide {
            (if far { size.x - ms.off.x } else { 0.0 }, 0.0, ms.off.x, size.y)
        } else {
            (0.0, if far { size.y - ms.off.y } else { 0.0 }, size.x, ms.off.y)
        };
        let set = |v: &mut Val, x: f32| {
            if *v != Val::Px(x) {
                *v = Val::Px(x);
            }
        };
        set(&mut n.left, left);
        set(&mut n.top, top);
        set(&mut n.width, width);
        set(&mut n.height, height);
    }
}
