//! The HUD's round gauges, each the movie's own clip (`InteractionGaugeBase` and its two kinds,
//! disassembled): the ring at the screen's middle filling red as Corvo chokes someone and blue as he
//! holds Use on a valve (`hud_chGauge_`, `InteractionGauge`: `HOLD [key]` beside it, a glow pulsing
//! behind), and the skip gauge at the bottom left (`hud_skGauge_`, `SkipCutSceneGauge`: `[F] Skip`).
//! The skip gauge is up for as long as a scene that can be skipped plays (the player input's tick,
//! 0x00AB0360: `m_bSkipSceneGaugeIsDisplayed`), and fills as Use or Enter is held
//! (`Dis_PlayerChoice_RequestSkip`, `DisTweaks_PlayerInput.m_fSkipMatineeButtonTime`).

use crate::flash::{Clip, Ease, FlashClip, MovieTimelines, PropsTo};
use crate::GameState;
use bevy::asset::embedded_asset;
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;
use bevy::window::PrimaryWindow;

pub struct SkipPlugin;

impl Plugin for SkipPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "radial.wgsl");
        app.add_plugins(UiMaterialPlugin::<RadialFill>::default())
            .init_resource::<SkipHold>()
            .init_resource::<Gauges>()
            .add_systems(OnEnter(GameState::InGame), |mut g: ResMut<Gauges>| *g = Gauges::default())
            .add_systems(Update, (skip_hold, show_gauges).chain().run_if(in_state(GameState::InGame)));
    }
}

const MOVIE: &str = "HUD";
const TEXTS: &str = "DisGFxMoviePlayerHUD_Texts";
/// `m_fSkipMatineeButtonTime` (the class default; Corvo's input tweak keeps it).
const HOLD: f32 = 1.0;
/// Where the fill starts: the ring's gap (turns clockwise from the top).
const START: f32 = 0.533;
/// `UpdateGlow`: how long the glow takes from one of its strengths to the other, and the two
const GLOW_SECS: f32 = 0.3;
const GLOW: [f32; 2] = [0.35, 0.85];

/// A ring filling round (the movie's `_mask_mc` wipe).
#[derive(AsBindGroup, Asset, TypePath, Clone, Debug)]
pub struct RadialFill {
    /// (share filled, start, alpha, -)
    #[uniform(0)]
    params: Vec4,
    #[texture(1)]
    #[sampler(2)]
    texture: Handle<Image>,
}

impl UiMaterial for RadialFill {
    fn fragment_shader() -> ShaderRef {
        "embedded://dishonored/radial.wgsl".into()
    }
}

/// How long the skip button has been held (and whether it must be let go first).
#[derive(Resource, Default)]
pub struct SkipHold {
    pub t: f32,
    spent: bool,
    /// a skip under way: how long since it was asked for, and whether the scene has jumped
    turn: Option<(f32, bool)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Choke,
    Valve,
    Skip,
}

impl Kind {
    fn symbol(self) -> &'static str {
        if self == Kind::Skip { "hud_skGauge_" } else { "hud_chGauge_" }
    }

    /// The gauge clip's frame, its filling ring's bitmap and size, the depth it lies at.
    fn face(self) -> (&'static str, u32, f32, u16) {
        match self {
            Kind::Choke => ("red", 467, 77.0, 14),
            Kind::Valve => ("blue", 486, 77.0, 14),
            Kind::Skip => ("blue", 603, 64.0, 7),
        }
    }

    /// The colour its glow and its words' glow take (`SetOffsetColor_Custom`), and its stroke's.
    fn tints(self) -> ([f32; 3], [f32; 3]) {
        if self == Kind::Choke {
            ([229.0, 23.0, 43.0], [150.0, 9.0, 9.0])
        } else {
            ([73.0, 166.0, 255.0], [23.0, 62.0, 229.0])
        }
    }

    fn act(self) -> crate::bindings::Act {
        if self == Kind::Choke { crate::bindings::Act::Block } else { crate::bindings::Act::Use }
    }
}

/// A gauge up.
struct Up {
    kind: Kind,
    root: Entity,
    /// the clip in two, what lies under the filling ring and over it, and the ring
    under: Entity,
    over: Entity,
    fill: Entity,
    /// `_gauge_mc`'s own place
    home: Vec2,
    /// closing, for so long
    closing: Option<f32>,
    /// until the glow turns, and which way it goes next
    glow: (f32, bool),
}

#[derive(Resource, Default)]
struct Gauges(Vec<Up>);

/// The button held through a scene: at the tweak's time it is skipped (let go before the
/// next). The view goes black over `SKIP_END`, the scene jumps to that long before its end, and
/// the view comes back as it plays out (`SeqAct_Interp`'s `m_SkipMode` and `m_FadeTime`,
/// 0x00623B80, 0x006241E0).
fn skip_hold(
    time: Res<Time<Real>>,
    mut fade: ResMut<crate::matinee::CinematicFade>,
    mut ui: ResMut<crate::kismet::ScriptUi>,
    mut stop: MessageWriter<crate::audio::StopEvent>,
    keys: Res<ButtonInput<KeyCode>>,
    bind: Res<crate::bindings::Bindings>,
    st: Res<crate::matinee::MatineeState>,
    vm: Option<ResMut<crate::kismet::Vm>>,
    mut hold: ResMut<SkipHold>,
    menu: Res<crate::menu::Menu>,
) {
    // (the main menu's flying camera is no scene to skip: its keys are the menu's)
    if menu.in_main() {
        hold.t = 0.0;
        hold.spent = true;
        return;
    }
    let Some(mut vm) = vm else { return };
    if let Some((t, jumped)) = hold.turn {
        use crate::kismet::SKIP_END;
        let t = t + time.delta_secs();
        if t >= SKIP_END && !jumped {
            for (text, event) in vm.skip_cinematics() {
                ui.unsay(&text);
                stop.write(crate::audio::StopEvent(crate::audio::event_id(&event)));
            }
        }
        fade.1 = if t < SKIP_END { t / SKIP_END } else { (2.0 - t / SKIP_END).max(0.0) };
        hold.turn = (t < 2.0 * SKIP_END).then_some((t, t >= SKIP_END));
    }
    let held = bind.held_anyway(crate::bindings::Act::Use) || keys.pressed(KeyCode::Enter);
    if !held {
        hold.t = 0.0;
        hold.spent = false;
        return;
    }
    if hold.spent || hold.turn.is_some() || !(st.camera.is_some() || vm.held_scene()) || !vm.can_skip() {
        hold.t = 0.0;
        return;
    }
    hold.t += time.delta_secs();
    if hold.t >= HOLD {
        hold.t = 0.0;
        hold.spent = true;
        hold.turn = Some((0.0, false));
    }
}

/// `Open`: the gauge's clip, in two about its filling ring.
#[allow(clippy::too_many_arguments)]
fn open(commands: &mut Commands, kind: Kind, tl: &std::sync::Arc<dhcook::format::Timelines>, data: &crate::gamedata::Data, ring: Handle<Image>, mats: &mut Assets<RadialFill>, at: Vec2, s: f32, hud: Entity) -> Option<Up> {
    let (frame, _, _, depth) = kind.face();
    let mut fc = FlashClip::new(MOVIE, tl.clone(), Clip::export(tl, kind.symbol())?).real().with_texts();
    fc.scale = s;
    fc.goto("_gauge_mc", frame, false);
    let home = fc.props("_gauge_mc").map(|p| Vec2::new(p.x, p.y))?;
    let key = crate::bindings::hint(kind.act());
    let (glow, stroke) = kind.tints();
    match kind {
        Kind::Skip => {
            fc.set_text("_gauge_mc._txt", crate::keytext::html(&format!("{key} {}", data.text(TEXTS, "t_SkipScene"))));
        }
        _ => {
            let words = crate::keytext::html(&format!("{} {key}", data.text(TEXTS, "t_Hold").to_uppercase()));
            for t in ["txt_mc", "txtGlow_mc"] {
                fc.set_text(&format!("_gauge_mc._txt_mc.{t}.txt"), words.clone());
            }
            let tint = |c: [f32; 3], a: f32| [0.0, 0.0, 0.0, a, c[0], c[1], c[2], 0.0];
            if let Some(g) = fc.clip.child_mut("_gauge_mc") {
                for (n, c, a) in [("_glow_mc", glow, 1.0), ("_bkgdTxt_mc", stroke, 0.2)] {
                    if let Some((_, cx)) = g.placed_mut(n) {
                        *cx = tint(c, a);
                    }
                }
                if let Some((_, cx)) = g.child_mut("_txt_mc").and_then(|t| t.placed_mut("txtGlow_mc")) {
                    *cx = tint(glow, 1.0);
                }
            }
        }
    }
    fc.alpha = 0.0;
    fc.set("", PropsTo::default().scale(1.15));
    fc.tween("", PropsTo::default().alpha(1.0).scale(1.0), 0.5, Ease::StrongOut);
    fc.set("_gauge_mc", PropsTo::default().x(home.x - 20.0));
    fc.tween("_gauge_mc", PropsTo::default().x(home.x), 0.25, Ease::BackOut);
    fc.set("_gauge_mc._bkgdTxt_mc", PropsTo::default().x(60.0));
    fc.tween("_gauge_mc._bkgdTxt_mc", PropsTo::default().x(0.0), 0.35, Ease::BackOut);
    let node = || (Node { position_type: PositionType::Absolute, ..default() }, Pickable::IGNORE);
    let root = commands
        .spawn((Node { position_type: PositionType::Absolute, left: Val::Px(at.x), top: Val::Px(at.y), ..default() }, GlobalZIndex(5), Pickable::IGNORE, ChildOf(hud), DespawnOnExit(GameState::InGame)))
        .id();
    // (the wipe is no rectangle: the ring drawn by a material of its own, the clip's own unseen)
    let half = |mut fc: FlashClip, under: bool| {
        if let Some(g) = fc.clip.child_mut("_gauge_mc") {
            for (d, ..) in g.placements() {
                if d == depth || (d < depth) != under {
                    if let Some((_, cx)) = g.placed_at_mut(d) {
                        *cx = [0.0; 8];
                    }
                }
            }
        }
        fc
    };
    let twin = fc.twin();
    let under = commands.spawn((half(fc, true), node(), ChildOf(root))).id();
    let fill = commands.spawn((MaterialNode(mats.add(RadialFill { params: Vec4::new(0.0, START, 0.0, 0.0), texture: ring })), node(), ChildOf(root))).id();
    let over = commands.spawn((half(twin, false), node(), ChildOf(root))).id();
    Some(Up { kind, root, under, over, fill, home, closing: None, glow: (0.0, true) })
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn show_gauges(
    mut commands: Commands,
    time: Res<Time<Real>>,
    window: Query<&Window, With<PrimaryWindow>>,
    hud: Query<Entity, With<crate::hud::HudRoot>>,
    (choking, valve, hold, st, vm): (Query<&crate::combat::Choking>, Res<crate::usables::HoldGauge>, Res<SkipHold>, Res<crate::matinee::MatineeState>, Option<Res<crate::kismet::Vm>>),
    (menu, data): (Res<crate::menu::Menu>, Res<crate::gamedata::Data>),
    mut gauges: ResMut<Gauges>,
    mut timelines: ResMut<MovieTimelines>,
    (mut ui, mut images, mut mats): (ResMut<crate::ui_images::UiImages>, ResMut<Assets<Image>>, ResMut<Assets<RadialFill>>),
    mut clips: Query<&mut FlashClip>,
    mut nodes: Query<(&mut Node, &mut Visibility), Without<FlashClip>>,
    hidden: Res<crate::menu::HudHidden>,
    fills: Query<&MaterialNode<RadialFill>>,
) {
    let Ok(w) = window.single() else { return };
    let ms = crate::hud::MovieSpace::of(w);
    let dt = time.delta_secs();
    let scene = !menu.in_main() && hold.turn.is_none() && vm.as_ref().is_some_and(|v| (st.camera.is_some() || v.held_scene()) && v.can_skip());
    let want = |k: Kind| match k {
        Kind::Choke => choking.iter().next().map(|c| (c.t / c.duration.max(0.01)).clamp(0.0, 1.0)),
        Kind::Valve => valve.0.map(|v| v.clamp(0.0, 1.0)),
        Kind::Skip => scene.then(|| (hold.t / HOLD).clamp(0.0, 1.0)),
    };
    // the skip gauge at the safe area's left, where the lower stripe begins (720 - `_stripeH`)
    let at = |k: Kind| if k == Kind::Skip { ms.px(Vec2::new(ms.min.x, 720.0 - crate::hud::STRIPE_H)) } else { ms.px(Vec2::new(640.0, 360.0)) };
    for k in [Kind::Choke, Kind::Valve, Kind::Skip] {
        if want(k).is_none() || gauges.0.iter().any(|g| g.kind == k && g.closing.is_none()) {
            continue;
        }
        let (Ok(h), Some(tl)) = (hud.single(), timelines.get(MOVIE)) else { return };
        let Some((ring, _)) = ui.base(&mut images, MOVIE, k.face().1) else { continue };
        if let Some(up) = open(&mut commands, k, &tl, &data, ring, &mut mats, at(k), ms.s, h) {
            gauges.0.push(up);
        }
    }
    gauges.0.retain_mut(|g| {
        let Ok([mut under, mut over]) = clips.get_many_mut([g.under, g.over]) else { return true };
        let share = want(g.kind);
        if share.is_none() && g.closing.is_none() {
            // `Close`
            g.closing = Some(0.0);
            for fc in [&mut under, &mut over] {
                let (path, scale) = if g.kind == Kind::Skip { ("_gauge_mc", 1.2) } else { ("", 1.3) };
                fc.tween(path, PropsTo::default().alpha(0.0).scale(scale), 0.25, Ease::StrongOut);
            }
        }
        if let Some(t) = g.closing.as_mut() {
            *t += dt;
            if *t >= 0.25 {
                commands.entity(g.root).try_despawn();
                return false;
            }
        }
        if let Ok((mut n, mut v)) = nodes.get_mut(g.root) {
            let p = at(g.kind);
            n.left = Val::Px(p.x);
            n.top = Val::Px(p.y);
            *v = if g.kind == Kind::Skip { hidden.over_scenes() } else { Visibility::Inherited };
        }
        for fc in [&mut under, &mut over] {
            fc.scale = ms.s;
        }
        // `SetGauge`: the pointer round, a valve's cogs turning
        if let Some(v) = share {
            let frame = (v * 100.0) as usize + 1;
            over.goto_frame("_gauge_mc._indic_mc", frame, false);
            for c in 0..3 {
                under.goto_frame(&format!("_gauge_mc._gear{c}_mc"), frame, false);
            }
        }
        // `UpdateGlow`: its strength back and forth
        if g.kind != Kind::Skip {
            g.glow.0 -= dt;
            if g.glow.0 <= 0.0 {
                let to = GLOW[!g.glow.1 as usize];
                under.tween("_gauge_mc._glow_mc", PropsTo::default().alpha(to), GLOW_SECS, Ease::StrongOut);
                over.tween("_gauge_mc._txt_mc.txtGlow_mc", PropsTo::default().alpha(to), GLOW_SECS, Ease::StrongOut);
                g.glow = (GLOW_SECS, !g.glow.1);
            }
        }
        // the ring, as the clip stands
        if let (Some(r), Some(m), Ok((mut n, _)), Ok(mat)) = (over.props(""), over.props("_gauge_mc"), nodes.get_mut(g.fill), fills.get(g.fill)) {
            let size = g.kind.face().2;
            let k = Vec2::new(r.xscale * m.xscale, r.yscale * m.yscale);
            let c = Vec2::new(m.x * r.xscale, g.home.y * r.yscale);
            n.left = Val::Px((c.x - size * 0.5 * k.x) * ms.s);
            n.top = Val::Px((c.y - size * 0.5 * k.y) * ms.s);
            n.width = Val::Px(size * k.x * ms.s);
            n.height = Val::Px(size * k.y * ms.s);
            if let Some(mut mat) = mats.get_mut(&mat.0) {
                let share = share.unwrap_or(mat.params.x);
                mat.params = Vec4::new(share, START, r.alpha * m.alpha, 0.0);
            }
        }
        true
    });
}
