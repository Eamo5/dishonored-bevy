//! Player melee: Corvo's sword (view model), attacks, assassinations, blocking/parrying,
//! chokeholds, and receiving damage.

use crate::gameplay::{HitKind, Noise, NoiseKind, NpcHit, NpcStagger, PlayerHit, PlayerStats};
use crate::level::{GameAssets, LevelSpawnSet};
use crate::npc::{Alert, Mode, Npc};
use crate::player::{Player, PlayerCamera};
use crate::world_light::{LitActor, WorldLighting};
use crate::GameState;
use bevy::camera::visibility::RenderLayers;
use bevy::light::NotShadowCaster;
use bevy::mesh::MeshTag;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions};
use bevy_rapier3d::prelude::{CollisionGroups, Group, QueryFilter, ReadRapierContext};
use std::f32::consts::FRAC_PI_2;

pub struct CombatPlugin;

impl Plugin for CombatPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Specials>()
            .init_resource::<Versus>()
            .init_resource::<FinisherPace>()
            .add_systems(OnEnter(GameState::InGame), spawn_view_model.after(LevelSpawnSet).after(crate::player::spawn_player))
            .add_systems(
                Update,
                (sword_input, assassinating, drop_hold, chokehold, receive_hits, vulnerable_post, versus, animate_view_model, special_moves).chain().after(crate::gadgets::grenade_focus).run_if(in_state(GameState::InGame)),
            )
            .add_systems(Update, (slide_into, crush.after(crate::player::PlayerMoveSet)).run_if(in_state(GameState::InGame)))
            .add_systems(Update, dramatic_deaths.after(crate::npc::npc_hits).run_if(in_state(GameState::InGame)));
    }
}

pub const VIEW_LAYER: usize = 1;

/// A dramatic target's death (its pawn's `m_bIsDramaticAssassinationTarget`: High Overseer
/// Campbell, Teague Martin at the lighthouse, the trials' marks) slows the world and
/// Corvo for a moment (`DisTweaks_PlayerPawn_Combat.m_DramaAssassinationParams`: both to 0.1 for 2 s,
/// in and out over 0.1 s each, real time), once, when the killing blow's damage type is a dramatic
/// one (`DishonoredDamageType.m_bDramaticSlowmo`: the blade's, a shot's or a bolt's, Wind Blast's, a
/// bite's; not an assassination's or a blast's, our reading of the flag). Before, they died at speed.
fn dramatic_deaths(
    mut hits: MessageReader<NpcHit>,
    npcs: Query<&Npc>,
    real: Res<Time<bevy::time::Real>>,
    data: Res<crate::gamedata::Data>,
    mut tc: ResMut<crate::gameplay::TimeControl>,
    mut st: Local<(Option<f32>, Vec<Entity>)>,
) {
    for h in hits.read() {
        let dramatic_kind = matches!(h.kind, HitKind::Sword | HitKind::ShortFatality | HitKind::Bullet | HitKind::ExplosiveBullet | HitKind::Bolt | HitKind::StickyGrenade | HitKind::Windblast | HitKind::Rats);
        if dramatic_kind && npcs.get(h.npc).is_ok_and(|n| n.dramatic && n.mode == crate::npc::Mode::Dead) && !st.1.contains(&h.npc) {
            st.1.push(h.npc);
            st.0 = Some(0.0);
            info!("drama: {} dies in slow motion", npcs.get(h.npc).map(|n| n.name.as_str()).unwrap_or(""));
        }
    }
    let Some(t) = st.0.as_mut() else { return };
    *t += real.delta_secs().min(0.1);
    let v = |k: &str, d: f32| data.pawn(&format!("drama.{k}"), d);
    let (warm, dur, cool) = (v("m_fWarmupTime", 0.1).max(0.001), v("m_fDuration", 2.0), v("m_fCooldownTime", 0.1).max(0.001));
    let k = drama_weight(*t, warm, dur, cool);
    let (world, own) = (v("m_fWorldDilation", 0.1), v("m_fPlayerDilation", 0.1));
    tc.drama = [1.0 + (world - 1.0) * k, 1.0 + (own - 1.0) * k];
    if *t > dur + cool {
        st.0 = None;
        tc.drama = [1.0, 1.0];
    }
}

/// How far into its slowing a dramatic death is (0 none .. 1 all) `t` s after it: in over `warm`,
/// held to `dur`, out over `cool`.
fn drama_weight(t: f32, warm: f32, dur: f32, cool: f32) -> f32 {
    if t < warm {
        t / warm
    } else if t < dur {
        1.0
    } else {
        (1.0 - (t - dur) / cool).clamp(0.0, 1.0)
    }
}

/// Corvo sliding into someone (`StatePlayerMasterSlide`'s impact, `m_SlideDamageInfo`: no harm to
/// characters): it stumbles, its strong reaction (as roshan's r614/blink research read the
/// slide's hit reaction), once a slide.
fn slide_into(
    slide: Res<crate::player::Slide>,
    player: Query<&Transform, With<Player>>,
    npcs: Query<(Entity, &crate::npc::Npc, &Transform), Without<Player>>,
    mut hits: MessageWriter<NpcHit>,
    mut struck: Local<Vec<Entity>>,
) {
    let (Some((_, dir, _)), Ok(pt)) = (slide.0, player.single()) else {
        struck.clear();
        return;
    };
    for (e, npc, nt) in &npcs {
        let to = (nt.translation - pt.translation).with_y(0.0);
        if npc.is_down() || npc.floored || struck.contains(&e) || to.length() > 1.0 || to.dot(dir) <= 0.0 || (nt.translation.y - pt.translation.y).abs() > 1.2 {
            continue;
        }
        struck.push(e);
        hits.write(NpcHit { npc: e, damage: 0.0, kind: HitKind::Slide, from: pt.translation });
        info!("slide: into {}", npc.name);
    }
}

/// How fast Corvo falls on someone to knock them down (m/s, `m_fMinCrushKnockdownSpeed`), and the
/// least time between two of it (s, `m_fCrushDamageRefireDelay`).
const CRUSH_KNOCKDOWN: f32 = 13.0;
const CRUSH_AGAIN: f32 = 0.25;

/// Whether feet at `feet`, falling, come down on a character's head whose middle is at `middle`.
fn lands_on(feet: Vec3, middle: Vec3) -> bool {
    let over = feet.y - (middle.y + 0.9);
    (feet - middle).with_y(0.0).length() < 0.6 && (-0.45..0.2).contains(&over)
}

/// Corvo coming down on someone (the pawn's `CrushedBy`, 0x00B57AF0, decoded for this rewrite):
/// unharmed, it staggers under him (`DisDamageType_CrushPush`, its strong reaction), or, at 13 m/s
/// or more, is knocked down the way he fell (`DisDamageType_CrushKnockdown`). Either sets it on him
/// as a blow would, and he is thrown off it (the engine's `JumpOffPawn`: up at 200 uu/s and his
/// half height more, across at 100 and his radius more, at random; ours off the side he is on).
fn crush(
    time: Res<Time>,
    mut player: Query<(&Transform, &mut Player)>,
    mut npcs: Query<(Entity, &mut crate::npc::Npc, &Transform), Without<Player>>,
    possession: Res<crate::possession::Possession>,
    mut hits: MessageWriter<NpcHit>,
    (mut last, mut falling): (Local<f32>, Local<f32>),
) {
    let Ok((pt, mut p)) = player.single_mut() else { return };
    *last += time.delta_secs();
    let speed = std::mem::replace(&mut *falling, if p.grounded { 0.0 } else { (-p.velocity.y).max(0.0) }).max(*falling);
    if speed < 1.0 || *last < CRUSH_AGAIN || possession.host.is_some() {
        return;
    }
    let feet = pt.translation - Vec3::Y * p.body().depth();
    for (e, mut npc, nt) in &mut npcs {
        if npc.is_down() || npc.floored || !lands_on(feet, nt.translation) {
            continue;
        }
        *last = 0.0;
        hits.write(NpcHit { npc: e, damage: 0.0, kind: HitKind::Slide, from: pt.translation });
        if speed > CRUSH_KNOCKDOWN {
            let on = p.velocity.with_y(0.0);
            let on = if on.length() > 1.0 { on } else { (nt.translation - pt.translation).with_y(0.0).normalize_or(-npc.forward()) * 2.0 };
            npc.knock = Some((on, crate::npc::Throw::Knock));
        }
        let a = rand::random::<f32>() * std::f32::consts::TAU;
        let off = (pt.translation - nt.translation).with_y(0.0);
        let off = if off.length() > 0.08 { off.normalize() } else { Vec3::new(a.cos(), 0.0, a.sin()) };
        p.velocity += off * 1.35;
        p.velocity.y = 2.9;
        p.grounded = false;
        info!("crush: Corvo lands on {} at {speed:.1} m/s", npc.name);
        return;
    }
}

/// A sword lock (`StatePlayerMasterVersus`): Corvo's blow and a guard's met (their attack
/// zones within `m_fVersusZoneMaxTime` of each other). Corvo mashes [Primary]
/// (`DUI_Context_Versus`: "Mash `GBA_Primary` !") and his presses, against his
/// `MeleeVersusMiniGame_WinBig` / `_WinMedium` / `_LoseMedium`, settle it: a big win leaves
/// the guard reeling (a fatality's opening), a medium one staggers it, a medium loss forces his
/// blade aside, and fewer presses throw him off balance, reeling, as it presses on.
#[derive(Resource, Default)]
pub struct Versus {
    pub npc: Option<Entity>,
    pub t: f32,
    pub presses: u32,
    /// locks begun and settled (the arms play each), and how the last went (1 big win,
    /// 2 medium win, 3 medium loss, 4 big loss)
    pub seq: u32,
    pub done_seq: u32,
    pub outcome: u8,
    /// the lock's aftermath left (s, its clip's until it unlocks): he can neither strike nor block
    pub reeling: f32,
}

/// How long the blades stay locked (s).
const VERSUS_TIME: f32 = 1.6;
/// How long a big loss leaves Corvo reeling (s: `Sword_Ready_Versus_BigLose`, 1.4, its
/// `DishonoredNotify_Stunned` at 1.3 then `StatePlayerMasterStunned`'s `m_fStunDuration` 0.1).
const VERSUS_BIG_LOSE: f32 = 1.4;
/// How near in time the two blows must land to lock (s: `m_fVersusZoneMaxTime` is 0.07 on
/// Corvo's attack zones; widened for the guards' coarser blow timing).
const VERSUS_ZONE: f32 = 0.12;
/// When Corvo's blow lands into his swing (s): in the last `m_fDamageZoneMaxTime` (0.05 s) of
/// his attack clips' `DishonoredNotify_AttackZone` (`Sword_Ready_Attack{Right,Left}_A_Small` end
/// at 0.346 / 0.343 s), as the original's zone handler opens it (roshan's r614/blink research
/// decoded it and measured the blow 0.30-0.35 s after the press).
const PLAYER_HIT: f32 = 0.29;
/// How far ahead of the eye a wall stops Corvo's blade (m: our reading of his swing's sweep).
const BLADE_WALL_REACH: f32 = 1.3;
/// The view's jolts (uu/s, `player::CameraShake`): his blade off a wall
/// (`DisTweaks_MeleeAttackPlayer.m_fCamShake_OnHitEnv`), off a parrying blade
/// (`DisTweaks_MeleeAttack.m_fCamShake_OnParry`), and a blocked blow's damage times
/// `DisTweaks_MeleeBlockPlayer.m_fBlockCameraShakeScale`.
const CAM_SHAKE_ON_HIT_ENV: f32 = 200.0;
const CAM_SHAKE_PARRIED: f32 = 175.0;
/// How far above and below the view a blow can be blocked (`DisTweaks_MeleeBlockPlayer`:
/// `m_fBlockAngle_Vertical_Up` 30, `_Down` 50 degrees), in radians.
const BLOCK_VERTICAL: (f32, f32) = (0.5235988, 0.87266463);
/// The sword's reach (m) at this speed along Corvo's facing (m/s), as its context's range test
/// has it (0x00C0A060 with the speed factor 0x00AB2050).
pub fn sword_reach(data: &crate::gamedata::Data, ahead: f32) -> f32 {
    context_reach(data, "melee.", (210.0, 0.5), ahead)
}

/// A context's reach (m) at this speed along Corvo's facing: its `<prefix>m_fMaxContextRange`
/// grown by its `m_fRayScalePercent` of the speed factor (the assassination's 275 uu and 1.25, the
/// drop assassination's 250 and 2.0; 0x00C0A060, 0x00C09D80).
pub fn context_reach(data: &crate::gamedata::Data, prefix: &str, (range, percent): (f32, f32), ahead: f32) -> f32 {
    let range = data.pawn(&format!("{prefix}m_fMaxContextRange"), range);
    let percent = data.pawn(&format!("{prefix}m_fRayScalePercent"), percent);
    let f = 1.0 + ((ahead * 100.0 - data.pawn("combat.m_fMinSpeedRayScale", 400.0)) * data.pawn("combat.m_fRaySpeedScale", 0.005)).clamp(0.0, data.pawn("combat.m_fRaySpeedScale_Max", 1.5));
    range * ((f - 1.0) * percent + 1.0) * 0.01
}

/// Adrenaline for a won parry (`m_fAdrenalineAddedParryWin`).
const PARRY_ADRENALINE: f32 = 20.0;
const CAM_SHAKE_BLOCK_SCALE: f32 = 6.0;
/// How hard a plain block (not a parry) pushes Corvo back (m/s: `DisTweaks_MeleeBlockPlayer`'s
/// `m_fKnockbackImpulse_Min` 500 to `_Max` 800 uu, as roshan's r614/blink research found the
/// blocker's hit handler applies it; where in that span a blow falls is our reading, at random).
const BLOCK_KNOCKBACK: (f32, f32) = (5.0, 8.0);

/// The sound of Corvo's sword on what it struck: the contact system's for its surface, else the
/// plain environment's.
fn sword_impact_sound<'a>(scene: &'a dhcook::format::Scene, struck: &str) -> Option<&'a str> {
    let find = |s: &str| scene.sword_impacts.iter().find(|i| i.against == s && !i.sound.is_empty()).map(|i| i.sound.as_str());
    find(struck).or_else(|| struck.starts_with("Env_").then(|| find("Environment")).flatten())
}

/// Can these two blows lock? A guard's blade blow (not a kick or a leap) landing within the
/// zone of Corvo's, each facing the other (Corvo within `m_fVersusAngle` 20 degrees of it, it
/// within its parry tweak's 90).
fn can_lock(npc: &Npc, nt: &Transform, at: Vec3, fwd: Vec3, dt_hit: impl Fn(f32) -> bool) -> bool {
    let Some((swing, t)) = npc.swing.as_ref().zip(npc.attack_t) else { return false };
    if npc.mode != Mode::Combat || !npc.has_sword || swing.no_versus || matches!(swing.kind, crate::npc::MoveKind::Bash | crate::npc::MoveKind::Jump) || !dt_hit(swing.hit - t) {
        return false;
    }
    let to_npc = (nt.translation - at).with_y(0.0).normalize_or_zero();
    fwd.with_y(0.0).normalize_or_zero().dot(to_npc) > 20f32.to_radians().cos() && npc.forward().dot(-to_npc) > 45f32.to_radians().cos()
}

/// The side a blow from `from` comes at Corvo (at `at`, facing `yaw`): 0 ahead, 1 behind,
/// 2 left, 3 right (`ECardinalDirection`, as the hit reactions are chosen).
pub fn side_of(from: Vec3, at: Vec3, yaw: f32) -> u8 {
    let to = (from - at).with_y(0.0);
    let fwd = Quat::from_rotation_y(yaw) * Vec3::NEG_Z;
    let (f, r) = (to.dot(fwd), to.dot(fwd.cross(Vec3::Y)));
    if f.abs() >= r.abs() {
        if f >= 0.0 { 0 } else { 1 }
    } else if r >= 0.0 {
        3
    } else {
        2
    }
}

/// The blades lock: the guard's blow is spent, both hold.
fn lock_blades(v: &mut Versus, e: Entity, npc: &mut Npc, at: Vec3, sfx: &mut MessageWriter<crate::audio::PostEvent>, noise: &mut MessageWriter<Noise>) {
    v.npc = Some(e);
    v.t = 0.0;
    v.presses = 0;
    v.seq += 1;
    npc.attack_t = None;
    npc.swing = None;
    npc.versus = true;
    npc.gesture(4);
    info!("sword lock with {}", npc.name);
    sfx.write(crate::audio::PostEvent::named("Snd_Imp_Sword_vs_Sword_ak", Some(at)));
    noise.write(Noise { corvo: true, pos: at, radius: 8.0, kind: NoiseKind::Threatening });
}

/// The lock under way: Corvo's presses, then how it ends.
#[allow(clippy::too_many_arguments)]
fn versus(
    time: Res<Time>,
    paused: Res<crate::hud::Paused>,
    bind: Res<crate::bindings::Bindings>,
    mut v: ResMut<Versus>,
    data: Res<crate::gamedata::Data>,
    stats: Res<PlayerStats>,
    mut player: Query<(&Transform, &mut Player, &mut Sword), Without<Npc>>,
    mut npcs: Query<(&mut Npc, &Transform), Without<Player>>,
    mut sfx: MessageWriter<crate::audio::PostEvent>,
    (arms, level): (Query<&crate::anim::Animator, With<crate::arms::ArmsRoot>>, Option<Res<crate::level::LevelInfo>>),
) {
    if paused.0 { return; }
    let Some(e) = v.npc else { return };
    let Ok((pt, mut p, mut sword)) = player.single_mut() else { return };
    let Ok((mut npc, nt)) = npcs.get_mut(e) else {
        v.npc = None;
        return;
    };
    if npc.is_down() || stats.dead {
        npc.versus = false;
        v.npc = None;
        return;
    }
    v.t += time.delta_secs();
    if bind.just_pressed(crate::bindings::Act::Primary) {
        v.presses += 1;
    }
    // Corvo faces it at a blade's length, his eyes level
    let to = (nt.translation - pt.translation).with_y(0.0);
    let k = (time.delta_secs() * 10.0).min(1.0);
    if to.length() > 0.1 {
        let want = (-to.x).atan2(-to.z);
        let d = (want - p.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        p.yaw += d * k;
    }
    p.pitch += (-0.05 - p.pitch) * k;
    let gap = (to.length() - 1.3).clamp(-1.0, 1.0);
    let pull = to.normalize_or_zero() * gap * 6.0;
    p.velocity = Vec3::new(pull.x, p.velocity.y, pull.z);
    sword.swing = 0.0;
    sword.blocking = false;
    let attr = |k: &str, d: f32| data.0.attributes.get(k).map(|a| a[1]).unwrap_or(d);
    let (big, medium, lose) = (attr("MeleeVersusMiniGame_WinBig", 10.0), attr("MeleeVersusMiniGame_WinMedium", 5.0), attr("MeleeVersusMiniGame_LoseMedium", 2.0));
    // (the Sword Crossing upgrade, `Twk_Upgrade_Sword`'s `VersusMiniGameBonus` 3: so many presses
    // to the good, as we read "more effective when locking blades")
    let bonus: f32 = data.0.upgrades.iter().filter(|u| stats.upgrades.contains(&u.id)).flat_map(|u| &u.attributes).filter(|(a, _)| a == "VersusMiniGameBonus").map(|(_, b)| *b).sum();
    let n = v.presses as f32 + bonus.max(0.0);
    if n < big && v.t < VERSUS_TIME {
        return;
    }
    v.npc = None;
    npc.versus = false;
    v.done_seq = v.seq;
    let away = (pt.translation - nt.translation).with_y(0.0).normalize_or_zero();
    v.outcome = if n >= big {
        // its guard broken wide: the next blow is a fatality
        npc.stagger = 2.0;
        npc.gesture(5);
        1
    } else if n >= medium {
        npc.stagger = 0.9;
        npc.gesture(6);
        2
    } else if n >= lose {
        // a medium loss: his blade forced aside (`Sword_Ready_Versus_MediumLose`), its own win
        // (`Sword_Versus_MediumWin`)
        npc.gesture(7);
        npc.attack_cd = npc.attack_cd.max(0.3);
        sword.recoil = 0.6;
        p.velocity += away * 2.5;
        3
    } else {
        // a big loss: Corvo is thrown off balance, reeling (`Sword_Ready_Versus_BigLose`), and it
        // presses on (`Sword_Versus_BigWin`)
        npc.gesture(25);
        // (its win's swing under way before it strikes again, while he still reels: our reading)
        npc.attack_cd = 0.6;
        sword.recoil = VERSUS_BIG_LOSE;
        p.velocity += away * 5.0;
        sfx.write(crate::audio::PostEvent::named("Snd_Imp_Sword_vs_Sword_ak", Some(nt.translation + Vec3::Y)));
        4
    };
    // (his hands his own again at its clip's `DisNotify_AnimStateUnlock`: 1.46 s into the big win,
    // 1.29 into the medium one, 1.88 into the medium loss; the big loss, its `DishonoredNotify_Stunned`
    // and the stun, 1.4 s)
    let clip = ["", "Sword_Ready_Versus_BigWin", "Sword_Ready_Versus_MediumWin", "Sword_Ready_Versus_MediumLose", "Sword_Ready_Versus_BigLose"][v.outcome as usize];
    let unlock = arms.iter().next().zip(level.as_ref()).and_then(|(anim, l)| anim.lib.find(clip).and_then(|c| anim.lib.marks(&l.scene).remove(&c)).and_then(|m| m.unlock));
    v.reeling = unlock.unwrap_or(if v.outcome == 4 { VERSUS_BIG_LOSE } else { 0.0 });
    // (a big win's guard broken still when his hands are his own again: a second for the
    // finisher after his win's swing, our reading; before, its 2 s ran out in the 1.46 s his own
    // win's clip holds him, and no big win ever led to a finisher, so The Brigmore Witches'
    // dream Corvo, kept from dying and sent back in aware once his blink points were found, could
    // not be beaten)
    if v.outcome == 1 {
        npc.stagger = npc.stagger.max(v.reeling + 2.0);
    }
    info!("sword lock: {} presses in {:.2} s -> {} (his hands back in {:.2} s)", v.presses, v.t, ["", "big win", "win", "loss", "big loss"][v.outcome as usize], v.reeling);
}

/// What Corvo could do to someone now, as his attacks would find them (the HUD's special
/// interaction icons): assassinate, choke, a drop assassination, a Blood Thirst fatality.
#[derive(Resource, Default)]
pub struct Specials {
    pub assassinate: bool,
    pub choke: bool,
    pub drop: bool,
    pub adrenaline: bool,
}

/// The moves within reach (the targets the attack and the chokehold would take).
#[allow(clippy::too_many_arguments)]
fn special_moves(
    mut sp: ResMut<Specials>,
    (stats, attrs, possession, carry, held): (Res<PlayerStats>, Res<crate::gamedata::Attrs>, Res<crate::possession::Possession>, Res<crate::carry::Carry>, Res<crate::props::Held>),
    player: Query<(&Transform, &Player), Without<Npc>>,
    grabbed: Query<(), With<crate::npc::Grabbed>>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    npcs: Query<(Entity, &Npc, &Transform), Without<Player>>,
    (switches, rigs): (Res<crate::kismet::ScriptSwitches>, Query<&crate::anim::Animator, With<Npc>>),
) {
    *sp = Specials::default();
    let (Ok((pt, p)), Ok(cg)) = (player.single(), cam.single()) else { return };
    if stats.dead || p.locked || possession.host.is_some() || carry.carrying() || held.busy() || !grabbed.is_empty() {
        return;
    }
    let eye = cg.translation();
    let fwd = cg.forward().as_vec3();
    let armed = !stats.sheathed && !stats.unarmed;
    // falling onto someone
    if armed && !p.grounded && p.velocity.y < -2.5 {
        let feet = pt.translation - Vec3::Y * (crate::player::STAND_HALF + crate::player::RADIUS);
        sp.drop = npcs.iter().filter(|(_, n, _)| !n.is_down() && n.kind != crate::npc::Kind::Creature).any(|(_, _, nt)| {
            let d = nt.translation + Vec3::Y * crate::npc::NPC_CENTER - feet;
            d.with_y(0.0).length() < 1.6 && d.y < 0.6 && d.y > -6.0
        });
        return;
    }
    let to_player = |nt: &Transform| (pt.translation - nt.translation).with_y(0.0).normalize_or_zero();
    // the sword's reach: someone unaware of him, from behind
    if armed {
        // (as the attack would take it: the one it reaches, one with its part in it)
        if let Some((e, npc, nt)) = nearest_target(eye, fwd, 2.75, 0.55, npcs.iter()).and_then(|(e, _)| npcs.get(e).ok()) {
            let behind = npc.forward().dot(to_player(nt)) < -0.2;
            let unaware = npc.alert != Alert::Combat || !npc.sees_player;
            let takes = takes_assassination(npc, rigs.get(e).ok().map(|a| a.lib.as_ref()));
            // (one Pull holds up: from any side, whatever it knows)
            let held = npc.pulled.as_ref().is_some_and(|pl| pl.lifted);
            sp.assassinate = takes && (held || assassinable(npc) && unaware && (behind || npc.alert == Alert::Unaware) && npc.mode != Mode::Combat);
        }
        if stats.power("BloodThirsty") > 0 && stats.adrenaline >= attrs.adrenaline_max {
            sp.adrenaline = nearest_target(eye, fwd, 2.6, 0.5, npcs.iter()).is_some();
        }
    }
    // the chokehold's: from behind, or someone off balance (not while the scripts forbid it,
    // `DisSeqAct_ToggleChoke`: the Tower's prologue showed the choke's line behind the Empress)
    if switches.0.choke_off {
        return;
    }
    if let Some((_, npc, nt)) = nearest_target(eye, fwd, 1.7, 0.6, npcs.iter()).and_then(|(e, _)| npcs.get(e).ok()) {
        let behind = npc.forward().dot(to_player(nt)) < 0.0;
        let fighting = npc.mode == Mode::Combat && npc.sees_player;
        let held = npc.pulled.as_ref().is_some_and(|pl| pl.lifted);
        sp.choke = !npc.is_down() && !npc.floored && npc.kind != crate::npc::Kind::Story && (held || if fighting { (npc.stagger > 0.0 || npc.open[1]) && npc.arms.vulnerable[1] } else { behind || npc.alert == Alert::Unaware });
    }
}

#[derive(Component, Default)]
pub struct Sword {
    /// > 0 while a swing is in progress (seconds elapsed)
    pub swing: f32,
    pub swing_dir: f32,
    /// swings begun (each a clip of the arms', a chained one before the last is over), and whether
    /// a press waits in this one's chain window to start the next
    pub swing_seq: u32,
    pub queued: bool,
    pub hit_done: bool,
    pub hold: f32,
    pub blocking: bool,
    pub block_t: f32,
    /// after a tap parry, a plain block for a while (`m_fForceBlockTimeOnPerfectParryTap`):
    /// no other parry until it ends
    pub forced_block: f32,
    pub parry_flash: f32,
    pub recoil: f32,
    /// swings stopped short (the arms play each's bounce), and whether the last met the world
    /// (`eDisWeaponMeleeState_BigHit`, `HitEnvironment`)
    pub bounce_seq: u32,
    pub bounce_wall: bool,
    /// drop assassinations made (the arms play each), and the side the victim was taken from
    /// (0 front, 1 back, 2 left, 3 right)
    pub drop_seq: u32,
    pub drop_dir: u8,
    /// ground assassinations made, and Corvo's clip for the last (`Sword_Ready_Assassination_*`)
    pub assassin_seq: u32,
    pub assassin_clip: String,
}

/// A synchronized assassination under way (`Sword_Ready_Assassination_<Fast?><Side><_CarryCorpse?>_Master`
/// with the victim's `Generic_Assassination_..._Slave`): Corvo held still for his clip while
/// the victim, set where its clip's `anchor_jnt` puts him, plays its own.
#[derive(Component)]
pub struct Assassinating {
    pub npc: Entity,
    pub t: f32,
    master: String,
    slave: String,
    len: Option<f32>,
    /// when Corvo is free again as his clip plays on (`DisNotify_AnimStateUnlock`)
    unlock: f32,
    /// its slow motion played (the kill cam's), its Blood Thirst slow motion
    slomo: bool,
    adrenaline: bool,
    /// real seconds it has taken
    real: f32,
}

#[derive(Component)]
pub struct ViewModel;

/// Animated sword frame inside the view model (the hand's IK target).
#[derive(Component)]
pub struct SwordGrip;

/// The sword meshes' parent: under the grip, or in Corvo's hand once the arms exist.
#[derive(Component)]
pub struct SwordModel;

/// Corvo's sword as its own rig (`PlySword_Anim_as`): it folds and unfolds with the arms'
/// equip clips (`arms::animate_sword`).
#[derive(Component)]
pub struct SwordRig;

/// A chokehold's timings, as roshan's r614/blink research decoded the choke's states
/// (`StatePlayerMasterChoke`): the hold lasts `ChokeTime` (1.5 s, less with Strong Arms) and the
/// victim's In clip (`Generic_Choke_In_Slave`, 0.667 s), the button kept down once its loop
/// begins; won, the Win chain plays out (`Sword_Choke_Win_Master`, 2.470 s), lost, the Lose
/// chain (`Sword_Choke_Lose_Master`, 2.229 s). Use held 0.2 s through the Win
/// (`m_fHoldTimeForAutoCarry`) lifts the body straight onto the shoulder
/// (`Sword_Choke_CarryCorpse_Master`).
pub const CHOKE_IN: f32 = 0.667;
pub const CHOKE_WIN: f32 = 2.470;
pub const CHOKE_LOSE: f32 = 2.229;
/// The victim's own way out of a lost choke (`Generic_Choke_Lose_Slave`, 1.5 s): free before
/// Corvo is, who is open to its blows from 0.674 s (`DisNotify_VulnerablePlayer`).
const CHOKE_LOSE_SLAVE: f32 = 1.5;
pub const AUTO_CARRY_HOLD: f32 = 0.2;

/// How a chokehold ended, and how long ago (s).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ChokeEnd {
    Win(f32),
    Lose(f32),
}

/// Active chokehold on an NPC.
#[derive(Component)]
pub struct Choking {
    pub npc: Entity,
    pub t: f32,
    pub duration: f32,
    /// won or lost (its chain playing out)
    pub end: Option<ChokeEnd>,
    /// Use held through the Win (s)
    pub use_held: f32,
    /// which way Corvo faced as it took hold: the victim held that way, his look kept about it
    pub yaw: f32,
}

pub fn spawn_view_model(
    mut commands: Commands,
    assets: Option<Res<GameAssets>>,
    mut wl: Option<ResMut<WorldLighting>>,
    cam: Query<Entity, With<PlayerCamera>>,
    player: Query<Entity, With<Player>>,
    level: Option<Res<crate::level::LevelInfo>>,
) {
    let Ok(cam) = cam.single() else { return };
    let slot = wl.as_mut().map(|w| w.alloc_slot()).unwrap_or(0);
    if let Ok(p) = player.single() {
        commands.entity(p).insert((LitActor { slot, probe_height: 0.5, brightness: 0.4, color: Vec3::splat(0.05), sun: 0.0, dominant: None }, Sword::default()));
    }
    // the view model renders in the scene camera as UE3's foreground group (its materials
    // project it with their own field of view in front of everything)
    commands.entity(cam).insert((RenderLayers::from_layers(&[0, VIEW_LAYER]), IsDefaultUiCamera));
    let root = commands
        .spawn((ViewModel, Transform::from_xyz(0.24, -0.21, -0.42), Visibility::default(), RenderLayers::layer(VIEW_LAYER)))
        .id();
    commands.entity(cam).add_child(root);
    if let Some(parts) = assets.as_ref().and_then(|a| a.props.get("player_sword")) {
        // the sword mesh points along +X from the grip: aim it forward and slightly up
        let grip = commands
            .spawn((
                SwordGrip,
                Transform::from_rotation(Quat::from_rotation_x(0.35) * Quat::from_rotation_y(FRAC_PI_2) * Quat::from_rotation_x(FRAC_PI_2)),
                Visibility::default(),
                RenderLayers::layer(VIEW_LAYER),
            ))
            .id();
        commands.entity(root).add_child(grip);
        let model = commands.spawn((SwordModel, Transform::IDENTITY, Visibility::default(), RenderLayers::layer(VIEW_LAYER))).id();
        commands.entity(grip).add_child(model);
        // its own rig where the map has it cooked (the folding blade), else the sword at rest
        let rig = level
            .as_ref()
            .and_then(|l| l.scene.prop_rigs.get("player_sword"))
            .and_then(|t| assets.as_ref().and_then(|a| a.npc_types.get(*t as usize)))
            .and_then(|v| v.as_ref());
        if let Some(rv) = rig {
            let bones = &rv.skeleton.bones;
            let joints: Vec<Entity> = bones
                .iter()
                .map(|b| commands.spawn((Transform::from_translation(Vec3::from(b.translation)).with_rotation(Quat::from_array(b.rotation).normalize()), Visibility::Inherited)).id())
                .collect();
            for (i, b) in bones.iter().enumerate() {
                let parent = if b.parent >= 0 && (b.parent as usize) < i { joints[b.parent as usize] } else { model };
                commands.entity(parent).add_child(joints[i]);
            }
            for (mesh, mat) in &rv.parts.view_parts {
                let mut m = commands.spawn((
                    Mesh3d(mesh.clone()),
                    MeshTag(slot),
                    bevy::mesh::skinning::SkinnedMesh { inverse_bindposes: rv.inverse_bindposes.clone(), joints: joints.clone() },
                    NotShadowCaster,
                    bevy::camera::visibility::NoFrustumCulling,
                    RenderLayers::layer(VIEW_LAYER),
                ));
                mat.apply(&mut m);
                let m = m.id();
                commands.entity(model).add_child(m);
            }
            if let Some(lib) = rv.anims.clone() {
                let mut anim = crate::anim::Animator::new(lib, &rv.skeleton, joints);
                anim.sounds = false;
                commands.entity(model).insert((SwordRig, anim));
            }
        } else {
            for (mesh, mat) in &parts.view_parts {
                let mut m = commands.spawn((Mesh3d(mesh.clone()), MeshTag(slot), NotShadowCaster, RenderLayers::layer(VIEW_LAYER)));
                mat.apply(&mut m);
                let m = m.id();
                commands.entity(model).add_child(m);
            }
        }
    }
}

/// May Corvo assassinate it (`DisItemContext_Assassinate`'s `m_AssassinateOnAwareness`, as
/// roshan's r614/blink research decoded it): unaware, surprised, suspicious or begging, from any
/// side; not fighting him, fearful or choked, and not running (`m_bCanAssassinateRunners` off).
fn assassinable(npc: &Npc) -> bool {
    let fighting = npc.mode == Mode::Combat && npc.alert == Alert::Combat;
    let running = npc.velocity.with_y(0.0).length() > (npc.gait[1] + npc.gait[2]) * 0.5;
    !fighting && !running && !matches!(npc.mode, Mode::Flee | Mode::Choked)
}

/// A target's dramatic death before Corvo or behind him (the targets and nobles:
/// `DramaticDeath_*_Slave` with Corvo's `Sword_DramaticDeath_*_Master`), if it has one.
fn dramatic_pair(lib: &crate::anim::CharAnims, front: bool) -> Option<(String, String)> {
    let slave = if front {
        lib.find_like("DramaticDeath_Front_", "_Slave").or_else(|| lib.find_like("Generic_DramaticDeath_Front_", "_Slave"))
    } else {
        lib.find_like("DramaticDeath_Back_", "_Slave").or_else(|| lib.find_like("Generic_DramaticDeath_Back_", "_Slave"))
    }?;
    let master = format!("Sword_{}", slave.trim_start_matches("Generic_").replace("_Slave", "_Master"));
    Some((master, slave))
}

/// Whether one has its part in an assassination: a person (a story character only with a
/// dramatic death of its own: Emily, the Empress, have none), with its victim's clips.
fn takes_assassination(npc: &Npc, lib: Option<&crate::anim::CharAnims>) -> bool {
    let Some(lib) = lib else { return false };
    let dramatic = dramatic_pair(lib, true).is_some() || dramatic_pair(lib, false).is_some();
    npc.kind != crate::npc::Kind::Creature
        && (npc.kind != crate::npc::Kind::Story || dramatic)
        && (dramatic || lib.find_like("Generic_Assassination_", "_Slave").is_some())
}

fn nearest_target<'a>(
    eye: Vec3,
    fwd: Vec3,
    range: f32,
    min_dot: f32,
    npcs: impl Iterator<Item = (Entity, &'a Npc, &'a Transform)>,
) -> Option<(Entity, f32)> {
    targets_within(eye, fwd, range, min_dot, npcs).first().copied()
}

/// Everyone standing within `range` of the eye and before it (`min_dot` off the view), the
/// nearest first.
fn targets_within<'a>(eye: Vec3, fwd: Vec3, range: f32, min_dot: f32, npcs: impl Iterator<Item = (Entity, &'a Npc, &'a Transform)>) -> Vec<(Entity, f32)> {
    let f = fwd.with_y(0.0).normalize_or_zero();
    let mut out: Vec<(Entity, f32)> = npcs
        .filter(|(_, npc, _)| !npc.is_down())
        .filter_map(|(e, _, t)| {
            let to = t.translation + Vec3::Y * 0.3 - eye;
            let d = to.length();
            (d <= range && (to.with_y(0.0).normalize_or_zero().dot(f) >= min_dot || d <= 0.8)).then_some((e, d))
        })
        .collect();
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    out
}

/// A finisher's pair for a blow from before the victim (`DisTweaks_Fatality`): its own dramatic
/// death for one who has it (the targets, Daud), else one of the front finishers, the small
/// ones on the side the blade swings (`Sword_Ready_Fatality_*_Master` with
/// `Generic_Fatality_*_Slave`). (The beheadings, `m_fBeheadRandomChance`, wait for the heads
/// to come off: the original swaps in a severed head the bodies here don't have.)
/// The finishers' chance of a beheading (`m_fBeheadRandomChance`; `DH_BEHEAD` for tests: always).
fn behead_chance(data: &crate::gamedata::Data) -> f32 {
    if std::env::var("DH_BEHEAD").is_ok() {
        1.0
    } else {
        data.pawn("fatality.m_fBeheadRandomChance", 0.25)
    }
}

fn fatality_pair(lib: &crate::anim::CharAnims, full: bool, behind: bool, behead: f32) -> Option<(String, String)> {
    if let Some(slave) = lib.find_like("DramaticDeath_Front_", "_Slave") {
        return Some((format!("Sword_{}", slave.replace("_Slave", "_Master")), slave));
    }
    // a tallboy's own, before it or behind it (`Generic_Fatality_Tallboy_*_Slave`)
    let tallboy = format!("Generic_Fatality_Tallboy_{}_Slave", if behind { "Back" } else { "Front" });
    if lib.find(&tallboy).is_some() {
        return Some((format!("Sword_Ready_Fatality_Tallboy_{}_Master", if behind { "Back" } else { "Front" }), tallboy));
    }
    // a beheading now and then (`m_HeadChop` by `m_fBeheadRandomChance`: Behead A or B), where
    // the victim has its part
    if rand::random::<f32>() < behead {
        let pick = if rand::random::<bool>() { "Behead_A" } else { "Behead_B" };
        let slave = format!("Generic_Fatality_{pick}_Slave");
        if lib.find(&slave).is_some() {
            return Some((format!("Sword_Ready_Fatality_{pick}_Master"), slave));
        }
    }
    // Corvo's sword's set (`m_Front` and `m_Front_Fast`: his other sides have none): a full
    // finisher or a fast one, else the other kind where the victim has no part in it
    let has = |set: &[&str]| -> Vec<String> { set.iter().map(|k| k.to_string()).filter(|k| lib.find(&format!("Generic_Fatality_{k}_Slave")).is_some()).collect() };
    let (fulls, fasts) = (has(&["Front_A", "Front_B"]), has(&["FastFront_A", "FastFront_B", "FastFront_C", "FastFront_D"]));
    let (want, other) = if full { (fulls, fasts) } else { (fasts, fulls) };
    let options = if want.is_empty() { other } else { want };
    let pick = options.get(rand::random_range(0..options.len().max(1)))?;
    Some((format!("Sword_Ready_Fatality_{pick}_Master"), format!("Generic_Fatality_{pick}_Slave")))
}

/// A short fatality's pair (`DisTweaks_MeleeAttackPlayer`'s `m_ForehandKill_Synced` /
/// `m_BackhandKill_Synced`): the forehand's states `ShortFatality_ForehandA` / `B` are
/// `Ready_Fatality_SmallFront_Right_A` / `B_Master` (his animation tweaks' state table, with the
/// sword's prefix), the backhand's the `Left` ones; the victim's `DisNPCAnim_ShortFatality_Forehand`
/// / `_Backhand` has the same two as its groups (`Generic_Fatality_SmallFront_<side>_<A|B>_Slave`,
/// `DisNPCAnimDefinitions`' entries 93 and 94). One of the two, where the victim has its part.
fn short_fatality_pair(lib: &crate::anim::CharAnims, forehand: bool) -> Option<(String, String)> {
    let side = if forehand { "Right" } else { "Left" };
    let first = if rand::random::<bool>() { "A" } else { "B" };
    [first, if first == "A" { "B" } else { "A" }].into_iter().find_map(|ab| {
        let slave = format!("Generic_Fatality_SmallFront_{side}_{ab}_Slave");
        lib.find(&slave).map(|_| (format!("Sword_Ready_Fatality_SmallFront_{side}_{ab}_Master"), slave))
    })
}

/// Corvo's finishers' pacing (`DisItemContext_Finisher`, as roshan's r614/blink research
/// decoded it): the fast ones left before a full one (`m_NumFinishersBeforeSlow`, 4-8), the
/// time after which a full one is due anyway once a fast one has played (`m_fTimeBeforeSlow`,
/// 90-120 s), when the last full one played and when the last in slow motion.
#[derive(Resource, Default)]
pub struct FinisherPace {
    fast_left: i32,
    full_after: f32,
    last_full: f32,
    seen_fast: bool,
    last_slomo: Option<f32>,
    primed: bool,
}

/// A blow's finisher rolls: a slow-motion finisher (`m_fSlomoFinisherRandomChance`, not within
/// `m_fMinTimeBetweenRandomSlomoFinisher` of the last, and only with the one foe on Corvo; never
/// for Blood Thirst's), and whether one would play at normal speed after all
/// (`m_fChanceSlomoFinisherWillBeNormalSpeed`).
#[derive(Clone, Copy)]
struct FinisherRoll {
    slomo: bool,
    realtime: bool,
}

impl FinisherPace {
    fn reset(&mut self, data: &crate::gamedata::Data, now: f32) {
        let (lo, hi) = (data.pawn("finisher.m_NumFinishersBeforeSlow_Min", 4.0), data.pawn("finisher.m_NumFinishersBeforeSlow_Max", 8.0));
        self.fast_left = (lo + rand::random::<f32>() * (hi - lo)) as i32;
        let (lo, hi) = (data.pawn("finisher.m_fTimeBeforeSlow_Min", 90.0), data.pawn("finisher.m_fTimeBeforeSlow_Max", 120.0));
        self.full_after = lo + rand::random::<f32>() * (hi - lo);
        self.last_full = now;
        self.seen_fast = false;
        self.primed = true;
    }

    fn roll(&mut self, data: &crate::gamedata::Data, now: f32, one_foe: bool, blood_thirst: bool) -> FinisherRoll {
        if !self.primed {
            self.reset(data, now);
        }
        let recent = self.last_slomo.is_some_and(|t| now - t < data.pawn("fatality.m_fMinTimeBetweenRandomSlomoFinisher", 30.0));
        let slomo = !blood_thirst && !recent && one_foe && rand::random::<f32>() <= data.pawn("fatality.m_fSlomoFinisherRandomChance", 0.75);
        FinisherRoll { slomo, realtime: rand::random::<f32>() <= data.pawn("fatality.m_fChanceSlomoFinisherWillBeNormalSpeed", 0.9) }
    }

    /// A full finisher, not a fast one: no more than the one foe on Corvo, no Bend Time, and
    /// the fast ones spent or the time come after one.
    fn full(&self, now: f32, one_foe: bool, bending: bool) -> bool {
        one_foe && !bending && (self.fast_left <= 0 || (self.seen_fast && now - self.last_full >= self.full_after))
    }

    fn played(&mut self, data: &crate::gamedata::Data, now: f32, full: bool, slomo: bool) {
        if full {
            self.reset(data, now);
        } else {
            self.fast_left -= 1;
            self.seen_fast = true;
        }
        if slomo {
            self.last_slomo = Some(now);
        }
    }
}

/// Whether a slow-motion finisher's clip slows time (`PSI_Gameplay_KillCamMode`): Off never,
/// Normal unless it rolled to play at normal speed, Frequent always.
fn finisher_dilates(mode: u8, roll: FinisherRoll) -> bool {
    roll.slomo
        && match mode {
            0 => false,
            1 => !roll.realtime,
            _ => true,
        }
}

/// A drop assassination under way: Corvo held, once he is down, until his clip unlocks him
/// (`Sword_Ready_Assassination_Drop*_Master`'s `DisNotify_AnimStateUnlock`: 1.84 s front, 1.79
/// back, 1.77 left, 1.59 right), no blow or block meanwhile; before, he could move and strike
/// again as the kill played.
#[derive(Component)]
pub struct DropHold {
    t: f32,
    unlock: Option<f32>,
    clip: String,
}

fn drop_hold(
    mut commands: Commands,
    time: Res<Time>,
    mut player: Query<(Entity, &mut Player, &mut DropHold)>,
    arms: Query<&crate::anim::Animator, With<crate::arms::ArmsRoot>>,
    level: Option<Res<crate::level::LevelInfo>>,
) {
    let Ok((pe, mut p, mut h)) = player.single_mut() else { return };
    if h.unlock.is_none() {
        let clip = h.clip.clone();
        h.unlock = Some(arms.iter().next().zip(level.as_ref()).and_then(|(anim, l)| anim.lib.find(&clip).and_then(|c| anim.lib.marks(&l.scene).remove(&c)).and_then(|m| m.unlock)).unwrap_or(1.8));
    }
    h.t += time.delta_secs();
    if h.t >= h.unlock.unwrap_or(1.8) {
        p.locked = false;
        commands.entity(pe).remove::<DropHold>();
        return;
    }
    if p.grounded && !p.locked {
        p.locked = true;
        p.velocity = Vec3::ZERO;
    }
}

/// A synchronized kill begun (an assassination, a finisher): the victim's clip given it, Corvo's
/// to his arms, and him held for it.
#[allow(clippy::too_many_arguments)]
fn begin_sync_kill(commands: &mut Commands, pe: Entity, sword: &mut Sword, p: &mut Player, e: Entity, master: String, slave: String, (slomo, adrenaline): (bool, bool)) {
    commands.entity(e).try_insert(crate::npc::AssassinClip(slave.clone()));
    sword.assassin_seq += 1;
    sword.assassin_clip = master.clone();
    sword.swing = 0.0;
    p.locked = true;
    p.velocity = Vec3::ZERO;
    commands.entity(pe).insert(Assassinating { npc: e, t: 0.0, master, slave, len: None, unlock: f32::INFINITY, slomo, adrenaline, real: 0.0 });
}

/// Whether a finisher plays in slow motion (`PSI_Gameplay_KillCamMode`, the fatality tweak's
/// `m_fSlomoFinisherRandomChance`): never, on the last foe fighting Corvo (else one in three),
/// or every time.
pub(crate) fn kill_cam(mode: u8, last_foe: bool) -> bool {
    match mode {
        0 => false,
        1 => last_foe || rand::random::<f32>() < 0.33,
        _ => true,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn sword_input(
    time: Res<Time>,
    swing_marks: Res<crate::arms::SwingMarks>,

    bind: Res<crate::bindings::Bindings>,
    cursor: Single<&CursorOptions>,
    scripted: Option<Res<crate::script::Scripted>>,
    (mut stats, attrs, possession, paused): (ResMut<PlayerStats>, Res<crate::gamedata::Attrs>, Res<crate::possession::Possession>, Res<crate::hud::Paused>),
    (mut hits, mut noise, mut sfx, mut rats): (MessageWriter<NpcHit>, MessageWriter<Noise>, MessageWriter<crate::audio::PostEvent>, MessageWriter<crate::swarm::KillRats>),
    mut player: Query<(Entity, &Transform, &mut Player, &mut Sword), Without<Npc>>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    mut npcs: Query<(Entity, &mut Npc, &Transform), Without<Player>>,
    (mut grabbed_q, carry, mut commands): (Query<&mut crate::npc::Grabbed>, Res<crate::carry::Carry>, Commands),
    (strikeables, mut struck, held, mut world_hits): (Query<(&crate::gameplay::Strikeable, &GlobalTransform)>, MessageWriter<crate::gameplay::Struck>, Res<crate::props::Held>, MessageWriter<crate::worlddamage::WorldDamage>),
    (mut versus, rigs, settings, data, mut fx, level): (
        ResMut<Versus>,
        Query<&crate::anim::Animator, With<Npc>>,
        Res<crate::settings::Settings>,
        Res<crate::gamedata::Data>,
        MessageWriter<crate::particles::SpawnEffect>,
        Option<Res<crate::level::LevelInfo>>,
    ),
    (mut pace, clock, rapier, surfaces, mut shake, attached): (ResMut<FinisherPace>, Res<crate::gameplay::TimeControl>, ReadRapierContext, Query<&crate::footsteps::ColliderSurfaces>, MessageWriter<crate::player::ShakeCamera>, Query<&crate::npcparts::NpcAttached>),
    holding: Query<(), With<DropHold>>,
) {
    if paused.0 || !holding.is_empty() { return; }
    let Ok((pe, pt, mut p, mut sword)) = player.single_mut() else { return };
    if std::env::var("DH_ATTACK_LOG").is_ok() && bind.just_pressed(crate::bindings::Act::Primary) {
        info!("attack: versus {} busy {} carrying {} dead {} locked {} host {} unarmed {} sheathed {}", versus.npc.is_some(), held.busy(), carry.carrying(), stats.dead, p.locked, possession.host.is_some(), stats.unarmed, stats.sheathed);
    }
    // locked blades: the presses are the lock's; a lock lost badly leaves him reeling
    versus.reeling = (versus.reeling - time.delta_secs()).max(0.0);
    if versus.npc.is_some() || versus.reeling > 0.0 {
        return;
    }
    // (with a body on the shoulder only an assassination is possible)
    let carrying = carry.carrying();
    if held.busy() || (carrying && !bind.just_pressed(crate::bindings::Act::Primary)) {
        sword.blocking = false;
        return;
    }
    let dt = time.delta_secs();
    sword.parry_flash = (sword.parry_flash - dt).max(0.0);
    sword.forced_block = (sword.forced_block - dt).max(0.0);
    sword.recoil = (sword.recoil - dt).max(0.0);
    // held by a weeper: attacks are spent struggling free
    if let Ok(mut g) = grabbed_q.single_mut() {
        if bind.just_pressed(crate::bindings::Act::Primary) && !stats.dead {
            g.presses += 1;
            sfx.write(crate::audio::PostEvent::named("Snd_P_Clothes_Grab_01_Cue_ak", Some(pt.translation)));
        }
        sword.blocking = false;
        return;
    }
    if stats.dead || p.locked || possession.host.is_some() || stats.unarmed {
        sword.blocking = false;
        return;
    }
    let grabbed = cursor.grab_mode != CursorGrabMode::None || scripted.is_some();
    // empty hands: attacking or blocking draws the sword (`hands.rs`)
    if stats.sheathed {
        sword.blocking = false;
        return;
    }
    let Ok(cg) = cam.single() else { return };
    let eye = cg.translation();
    let fwd = cg.forward().as_vec3();
    // an assassination: an unaware victim in reach, from behind (or unaware of him at all);
    // its side as the victim sees Corvo, quick unless he's sneaking, the carried body's
    // variant with one on his shoulder
    if grabbed && p.grounded && bind.just_pressed(crate::bindings::Act::Primary) && !bind.pressed(crate::bindings::Act::Block) {
        // (in its context's reach, 275 uu grown with his speed by 1.25 of the factor: as roshan's
        // r614/blink research decoded it; before, 2.75 m whatever his speed)
        let ahead = p.velocity.with_y(0.0).dot(fwd.with_y(0.0).normalize_or_zero()).max(0.0);
        let target = nearest_target(eye, fwd, context_reach(&data, "assassinate.", (275.0, 1.25), ahead), 0.55, npcs.iter().map(|(e, n, t)| (e, n, t)));
        if let Some((e, _)) = target {
            let (_, mut npc, nt) = npcs.get_mut(e).unwrap();
            let from = (pt.translation - nt.translation).with_y(0.0).normalize_or_zero();
            let f = npc.forward();
            // (the targets and nobles die their own dramatic deaths: `DramaticDeath_*_Slave`
            // with Corvo's `Sword_DramaticDeath_*_Master`, before him or behind him)
            let lib = rigs.get(e).ok().map(|a| a.lib.clone());
            let front = from.dot(f) >= 0.0;
            let dramatic = lib.as_ref().and_then(|l| dramatic_pair(l, front));
            let human = npc.kind != crate::npc::Kind::Creature && (npc.kind != crate::npc::Kind::Story || dramatic.is_some());
            if human && (npc.pulled.as_ref().is_some_and(|pl| pl.lifted) || assassinable(&npc)) {
                let right = f.cross(Vec3::Y);
                let side = if from.dot(f) > 0.707 {
                    "Front"
                } else if from.dot(f) < -0.707 {
                    "Back"
                } else if from.dot(right) < 0.0 {
                    "Left"
                } else {
                    "Right"
                };
                let pace = if p.crouched { "" } else { "Fast" };
                let carried = if carrying { "_CarryCorpse" } else { "" };
                let (master, slave) = dramatic.unwrap_or_else(|| (format!("Sword_Ready_Assassination_{pace}{side}{carried}_Master"), format!("Generic_Assassination_{pace}{side}{carried}_Slave")));
                // (one with no part in it, a tallboy: the blow lands as it always did)
                if lib.as_ref().is_some_and(|l| l.find(&slave).is_some()) {
                    hits.write(NpcHit { npc: e, damage: 999.0, kind: HitKind::Assassinate, from: pt.translation });
                    npc.attack_t = None;
                    let last = !others_fighting(&npcs, e, pt.translation);
                    begin_sync_kill(&mut commands, pe, &mut sword, &mut p, e, master, slave, (kill_cam(settings.kill_cam, last), false));
                    return;
                }
            }
        }
    }
    if carrying {
        sword.blocking = false;
        return;
    }
    // a drop assassination: attacking while falling onto someone
    if grabbed && bind.pressed(crate::bindings::Act::Primary) && !p.grounded && p.velocity.y < 0.0 && sword.swing == 0.0 {
        // (as roshan's r614/blink research decoded `DisItemContext_DropAssassinate`, 0x00C09A50: one
        // the assassination's awareness would allow, below him by no more than
        // `m_fMaxDropDistToTarget` (350 uu), within its context's reach of his eye (250 uu grown
        // with his speed by 2.0 of the factor); before, within 1.6 m across of his feet, whatever it
        // knew of him)
        let feet = pt.translation - Vec3::Y * (crate::player::STAND_HALF + crate::player::RADIUS);
        let ahead = p.velocity.with_y(0.0).dot(fwd.with_y(0.0).normalize_or_zero()).max(0.0);
        let reach = context_reach(&data, "drop.", (250.0, 2.0), ahead);
        let deepest = data.pawn("drop.m_fMaxDropDistToTarget", 350.0) * 0.01;
        let below = npcs
            .iter()
            .filter(|(_, n, _)| !n.is_down() && n.kind != crate::npc::Kind::Creature && assassinable(n))
            .map(|(e, n, nt)| (e, n, nt, nt.translation + Vec3::Y * crate::npc::NPC_CENTER - feet))
            .filter(|(_, _, nt, d)| d.y < 0.6 && pt.translation.y - (nt.translation.y + crate::npc::NPC_CENTER) <= deepest && (nt.translation + Vec3::Y * crate::npc::NPC_CENTER).distance(eye) < reach)
            .min_by(|a, b| a.3.length().total_cmp(&b.3.length()));
        if let Some((e, n, nt, _)) = below {
            // the side Corvo came from, as the victim faces
            let from = (pt.translation - nt.translation).with_y(0.0).normalize_or_zero();
            let f = n.forward();
            let right = f.cross(Vec3::Y);
            let dir = if from.dot(f) > 0.707 {
                0
            } else if from.dot(f) < -0.707 {
                1
            } else if from.dot(right) < 0.0 {
                2
            } else {
                3
            };
            hits.write(NpcHit { npc: e, damage: 999.0, kind: HitKind::Assassinate, from: pt.translation });
            commands.entity(e).try_insert((crate::npc::DropKilled(dir), crate::npc::DropHeight((p.air_peak - pt.translation.y).max(0.0))));
            sfx.write(crate::audio::PostEvent::named("Snd_Imp_Sword_on_Body_cue_ak", Some(nt.translation + Vec3::Y)));
            sword.drop_seq += 1;
            sword.drop_dir = dir;
            // (held through his clip until it unlocks him, once he's down: `drop_hold`)
            commands.entity(pe).insert(DropHold { t: 0.0, unlock: None, clip: ["Front", "Back", "Left", "Right"].map(|d| format!("Sword_Ready_Assassination_Drop{d}_Master"))[dir as usize % 4].clone() });
            // Falling Star: a little mana
            if attrs.drop_mana > 0.0 {
                stats.mana = (stats.mana + attrs.drop_mana).min(stats.max_mana);
            }
            // the body breaks the fall
            p.velocity.y = p.velocity.y.max(-3.0);
            p.fall_speed = 0.0;
            return;
        }
    }
    // Blood Thirst: with adrenaline full, Block + Primary is an instant fatality
    if grabbed && stats.power("BloodThirsty") > 0 && stats.adrenaline >= attrs.adrenaline_max && bind.pressed(crate::bindings::Act::Block) && bind.just_pressed(crate::bindings::Act::Primary) {
        if let Some((e, _)) = nearest_target(eye, fwd, 2.6, 0.5, npcs.iter()) {
            hits.write(NpcHit { npc: e, damage: 999.0, kind: HitKind::Fatality, from: pt.translation });
            stats.adrenaline = 0.0;
            // (the finisher played out, as the counters' are)
            let behind = npcs.get(e).is_ok_and(|(_, n, t)| n.forward().dot((pt.translation - t.translation).with_y(0.0).normalize_or_zero()) < -0.2);
            let (now, one_foe) = (time.elapsed_secs(), !others_fighting(&npcs, e, pt.translation));
            let roll = pace.roll(&data, now, one_foe, true);
            let full = pace.full(now, one_foe, clock.bend_remaining > 0.0);
            let pair = rigs.get(e).ok().filter(|_| npcs.get(e).is_ok_and(|(_, n, _)| n.kind != crate::npc::Kind::Creature)).and_then(|a| fatality_pair(&a.lib, full, behind, behead_chance(&data)));
            if let Some((master, slave)) = pair {
                // (its clip's adrenaline slow motion plays whatever the rolls)
                pace.played(&data, now, full, roll.slomo);
                begin_sync_kill(&mut commands, pe, &mut sword, &mut p, e, master, slave, (finisher_dilates(settings.kill_cam, roll), true));
            } else {
                sfx.write(crate::audio::PostEvent::named("Snd_Imp_Sword_on_Body_cue_ak", Some(pt.translation + Vec3::Y)));
                sword.swing = 0.001;
                sword.hit_done = true;
            }
            return;
        }
    }
    stats.adrenaline = stats.adrenaline.min(attrs.adrenaline_max);
    if sword.swing > 0.0 {
        sword.swing += dt * attrs.melee_rate;
        if !sword.hit_done && sword.swing > PLAYER_HIT {
            sword.hit_done = true;
            // (the rats in its cut, each missed at the sword's `m_fChanceToMissRats`, 0.3; before,
            // none escaped it)
            rats.write(crate::swarm::KillRats { at: eye + fwd * 1.5, radius: 0.9, by_player: true, source: eye, miss: data.pawn("melee.m_fChanceToMissRats", 0.3) });
            // the blade's reach (0x00C0A060, as roshan's r614/blink research decoded it): its
            // `m_fMaxContextRange` (210 uu), grown with his speed along his facing by
            // `m_fRayScalePercent` (0.5) of the speed factor `1 + clamp((v - m_fMinSpeedRayScale) x
            // m_fRaySpeedScale, 0, m_fRaySpeedScale_Max)` (400 uu/s, 0.005, 1.5): 283.5 uu sprinting
            // at 540; from the eye to their middle. (Before, it grew evenly with the speed's share of
            // a sprint, too far at a run)
            let ahead = p.velocity.with_y(0.0).dot(fwd.with_y(0.0).normalize_or_zero()).max(0.0);
            let reach = sword_reach(&data, ahead);
            let reach = (reach * reach + 0.25).sqrt();
            // (the blade's sweep meets everyone in its reach, each once a swing: the nearest takes
            // the blow as chosen, the others its cut, `m_AlreadyHitActors`, as roshan's
            // r614/blink research decoded it)
            let swept = targets_within(eye, fwd, reach, 0.55, npcs.iter());
            if let Some(&(e, _)) = swept.first() {
                // (a finisher's rolls as the blow begins: one that kills is a finisher only in
                // slow motion, one after Corvo's parry always)
                let (now, one_foe) = (time.elapsed_secs(), !others_fighting(&npcs, e, pt.translation));
                let roll = pace.roll(&data, now, one_foe, false);
                let (_, mut npc, nt) = npcs.get_mut(e).unwrap();
                let to_player = (pt.translation - nt.translation).with_y(0.0).normalize_or_zero();
                let behind = npc.forward().dot(to_player) < -0.2;
                if assassinable(&npc) {
                    hits.write(NpcHit { npc: e, damage: 999.0, kind: HitKind::Assassinate, from: pt.translation });
                } else if ((npc.stagger > 1.0 || (npc.open[0] && npc.min_health <= 0.0)) && npc.arms.vulnerable[0]) || (roll.slomo && attrs.sword_damage >= npc.health && npc.min_health <= 0.0 && npc.kind != crate::npc::Kind::Creature) {
                    // off balance after Corvo's parry (or dazed), or a blow that kills as a
                    // slow-motion finisher: a finisher (`DisTweaks_Fatality`), its pair played
                    // out where it can be
                    hits.write(NpcHit { npc: e, damage: 999.0, kind: HitKind::Fatality, from: pt.translation });
                    let human = npc.kind != crate::npc::Kind::Creature;
                    npc.attack_t = None;
                    let full = pace.full(now, one_foe, clock.bend_remaining > 0.0);
                    if let Some((master, slave)) = rigs.get(e).ok().filter(|_| human).and_then(|a| fatality_pair(&a.lib, full, behind, behead_chance(&data))) {
                        pace.played(&data, now, full, roll.slomo);
                        begin_sync_kill(&mut commands, pe, &mut sword, &mut p, e, master, slave, (finisher_dilates(settings.kill_cam, roll), false));
                        return;
                    }
                } else if can_lock(&npc, nt, pt.translation, fwd, |d| (-0.02..VERSUS_ZONE).contains(&d)) {
                    // its blow is about to land too: the blades lock
                    let at = nt.translation + Vec3::Y;
                    lock_blades(&mut versus, e, &mut npc, at, &mut sfx, &mut noise);
                } else if npc.dodging > 0.0 {
                    // it dodged the blow (`eDisMeleeResponse_Dodged`): the blade passes it by
                    npc.parries = 0;
                    if std::env::var("DH_MELEE_LOG").is_ok() {
                        info!("melee: {} dodged Corvo's blow", npc.name);
                    }
                } else if npc.mode == Mode::Combat && npc.sees_player && npc.attack_t.is_none() && npc.stagger <= 0.0 && rand::random::<f32>() < npc.parry_chance() {
                    // the guard parries (`m_ParryChanceOfStarting`, then `..OfChaining` up to
                    // `m_ParryChainsAllowed` in a row); a parry may break its guard, leaving it
                    // open
                    let broke = rand::random::<f32>() < npc.block_break_chance();
                    npc.parries += 1;
                    npc.gesture(1);
                    // and strikes back (`DisTweaks_NPCRiposte`)
                    if npc.has_move("Riposte") && !broke {
                        npc.riposte = 0.35;
                    }
                    if broke {
                        npc.parries = 0;
                        npc.stagger = 0.9;
                    }
                    noise.write(Noise { corvo: true, pos: nt.translation, radius: 8.0, kind: NoiseKind::Threatening });
                    sfx.write(crate::audio::PostEvent::named("Snd_Imp_Sword_vs_Sword_ak", Some(nt.translation + Vec3::Y)));
                    // (the blades' sparks where they meet, `Dis_ContactSystem`'s sword on sword)
                    if let Some(level) = level.as_ref() {
                        let to = (nt.translation - pt.translation).with_y(0.0).normalize_or_zero();
                        crate::impacts::spawn(&mut fx, &level.scene, crate::impacts::SWORD, "Sword", pt.translation + Vec3::Y * 1.45 + to * 0.7, -to);
                    }
                    sword.recoil = 0.3;
                    crate::rumble::play("contact.Sword.Sword.struck");
                    // (Corvo's swing bounces off its blade: `BigHit`, the view jolted)
                    sword.bounce_seq += 1;
                    sword.bounce_wall = false;
                    shake.write(crate::player::ShakeCamera(CAM_SHAKE_PARRIED));
                } else {
                    npc.parries = 0;
                    // a blow that kills someone before Corvo, its armour not taking it: played out
                    // with the victim (`m_fChanceOfSyncedAttack`: a short fatality)
                    let ty = level.as_ref().and_then(|l| npc.npc_type.and_then(|i| l.scene.npc_types.get(i as usize)));
                    let blade = crate::worlddamage::hit_type(HitKind::ShortFatality, 0.0, &attrs);
                    let short = (attrs.sword_damage >= npc.health
                        && npc.min_health <= 0.0
                        && npc.kind != crate::npc::Kind::Creature
                        && !p.crouched
                        && npc.forward().dot(to_player) > 0.0
                        && !crate::npc::armour_takes(ty, attached.iter().filter(|a| a.npc == e).map(|a| a.index), blade, false, true)
                        && rand::random::<f32>() < data.pawn("melee.m_fChanceOfSyncedAttack", 1.0))
                        .then(|| rigs.get(e).ok().and_then(|a| short_fatality_pair(&a.lib, sword.swing_dir > 0.0)))
                        .flatten();
                    if let Some((master, slave)) = short {
                        hits.write(NpcHit { npc: e, damage: attrs.sword_damage, kind: HitKind::ShortFatality, from: pt.translation });
                        npc.attack_t = None;
                        crate::rumble::play("contact.Sword.Body.striker");
                        if std::env::var_os("DH_MELEE_LOG").is_some() {
                            info!("melee: short fatality on {}: {master} / {slave}", npc.name);
                        }
                        begin_sync_kill(&mut commands, pe, &mut sword, &mut p, e, master, slave, (false, false));
                        return;
                    }
                    hits.write(NpcHit { npc: e, damage: attrs.sword_damage, kind: HitKind::Sword, from: pt.translation });
                    crate::rumble::play("contact.Sword.Body.striker");
                }
                for &(o, _) in swept.iter().skip(1) {
                    let Ok((_, mut other, ot)) = npcs.get_mut(o) else { continue };
                    if other.dodging > 0.0 {
                        continue;
                    }
                    if other.mode == Mode::Combat && other.sees_player && other.attack_t.is_none() && other.stagger <= 0.0 && rand::random::<f32>() < other.parry_chance() {
                        other.parries += 1;
                        other.gesture(1);
                        sfx.write(crate::audio::PostEvent::named("Snd_Imp_Sword_vs_Sword_ak", Some(ot.translation + Vec3::Y)));
                        continue;
                    }
                    other.parries = 0;
                    hits.write(NpcHit { npc: o, damage: attrs.sword_damage, kind: HitKind::Sword, from: pt.translation });
                }
            } else if let Some(e) = npcs
                .iter()
                .filter(|(_, n, _)| n.mode == Mode::Unconscious)
                .map(|(e, _, t)| (e, t.translation + Vec3::Y * 0.3))
                .filter(|(_, at)| (*at - eye).length() < 2.4 && (*at - eye).normalize_or_zero().dot(fwd) > 0.6)
                .min_by(|a, b| a.1.distance(eye).total_cmp(&b.1.distance(eye)))
                .map(|(e, _)| e)
            {
                // one lying knocked out: the blade kills them where they lie
                hits.write(NpcHit { npc: e, damage: attrs.sword_damage, kind: HitKind::Sword, from: pt.translation });
            } else if let Some((s, at)) = strikeables
                .iter()
                .map(|(s, g)| (s.0, g.translation()))
                .filter(|(_, at)| (*at - eye).length() < 2.4 && (*at - eye).normalize_or_zero().dot(fwd) > 0.5)
                .min_by(|a, b| a.1.distance(eye).total_cmp(&b.1.distance(eye)))
            {
                // a krust's shell
                struck.write(crate::gameplay::Struck { target: s, damage: attrs.sword_damage, kind: HitKind::Sword, at });
            } else {
                if std::env::var("DH_MELEE_LOG").is_ok() {
                    let near: Vec<(f32, f32)> = strikeables.iter().map(|(_, g)| ((g.translation() - eye).length(), (g.translation() - eye).normalize_or_zero().dot(fwd))).filter(|(d, _)| *d < 5.0).collect();
                    info!("melee: blade meets nothing it can strike (eye {eye:.2}; near {near:.2?})");
                }
                // the world: what the blade meets (a speaker, a crate the scripts listen to)
                use crate::worlddamage::{Reach, WorldDamage};
                world_hits.write(WorldDamage::player(Reach::Ray { from: eye, dir: fwd, len: 2.2 }, attrs.sword_damage, "DisDamageType_FastHit_Right"));
                // a wall in the blade's way: it strikes it and bounces off (`HitEnvironment`), with
                // the contact system's sparks and sound for the surface
                let world = QueryFilter::default().exclude_collider(pe).groups(CollisionGroups::new(Group::ALL, crate::level::GROUP_SHOT | crate::level::GROUP_PROP));
                if let (Ok(ctx), Some(level)) = (rapier.single(), level.as_ref()) {
                    if let Some((_, toi, surface, normal)) = crate::footsteps::ray_surface_normal(&ctx, &surfaces, eye, fwd, BLADE_WALL_REACH, world) {
                        let at = eye + fwd * toi;
                        let what = crate::impacts::struck(surface);
                        crate::impacts::spawn(&mut fx, &level.scene, crate::impacts::SWORD, what, at, normal);
                        if let Some(sound) = sword_impact_sound(&level.scene, what) {
                            sfx.write(crate::audio::PostEvent::named(sound, Some(at)));
                        }
                        noise.write(Noise { corvo: true, pos: at, radius: 8.0, kind: NoiseKind::Threatening });
                        shake.write(crate::player::ShakeCamera(CAM_SHAKE_ON_HIT_ENV));
                        sword.bounce_seq += 1;
                        sword.bounce_wall = true;
                        crate::rumble::play("contact.Weapon.Environment.striker");
                        info!("sword: strikes {what} {toi:.2} m ahead");
                    }
                }
            }
        }
        // (its clip's chain: a press in its window starts the next blow at its exit; else it is over
        // once it may be broken off, `DishonoredNotify_AttackInterruptable`; as roshan's r614/blink
        // research decoded the swing context's `m_ChainInputZone`, `m_bQueuedChain`)
        let (input, exit, end) = swing_marks.0.unwrap_or((None, None, None));
        if input.is_some_and(|(a, b)| (a..=b).contains(&sword.swing)) && bind.just_pressed(crate::bindings::Act::Primary) && !sword.blocking {
            sword.queued = true;
        }
        if sword.queued && exit.is_some_and(|x| sword.swing >= x) && grabbed {
            sword.queued = false;
            sword.swing = 0.001;
            sword.swing_seq = sword.swing_seq.wrapping_add(1);
            sword.hit_done = false;
            sword.swing_dir = if sword.swing_dir > 0.0 { -1.0 } else { 1.0 };
            sword.hold = 0.0;
            if std::env::var_os("DH_MELEE_LOG").is_some() {
                info!("melee: Corvo's blow chains into the next");
            }
        } else if sword.swing > end.unwrap_or(0.48) {
            sword.swing = 0.0;
            sword.queued = false;
        }
    }
    if !grabbed {
        return;
    }
    if bind.just_pressed(crate::bindings::Act::Primary) && sword.swing == 0.0 && !sword.blocking {
        sword.swing = 0.001;
        sword.swing_seq = sword.swing_seq.wrapping_add(1);
        sword.queued = false;
        sword.hit_done = false;
        sword.swing_dir = if sword.swing_dir > 0.0 { -1.0 } else { 1.0 };
        sword.hold = 0.0;
    }
    // block: hold GBA_Block (Ctrl) (not while reeling from a parried blow or a kick)
    if bind.pressed(crate::bindings::Act::Block) && sword.swing == 0.0 && sword.recoil <= 0.0 {
        sword.hold += dt;
        if !sword.blocking {
            sword.block_t = 0.0;
        }
        sword.blocking = true;
    } else {
        sword.blocking = false;
        sword.hold = 0.0;
    }
    if sword.blocking {
        sword.block_t += dt;
    }
}

#[cfg(test)]
mod finisher_tests {
    use super::*;
    use crate::gamedata::Data;

    #[test]
    fn fast_finishers_run_out_before_a_full_one() {
        let data = Data::default();
        let mut pace = FinisherPace::default();
        pace.roll(&data, 0.0, true, false);
        let fasts = pace.fast_left;
        assert!((4..=8).contains(&fasts));
        for i in 0..fasts {
            assert!(!pace.full(i as f32, true, false));
            pace.played(&data, i as f32, false, false);
        }
        assert!(pace.full(10.0, true, false));
        // not with another foe on Corvo, nor in Bend Time
        assert!(!pace.full(10.0, false, false));
        assert!(!pace.full(10.0, true, true));
        pace.played(&data, 10.0, true, false);
        assert!(!pace.full(11.0, true, false));
        // a full one is due anyway once its time has come after a fast one
        pace.played(&data, 12.0, false, false);
        assert!(pace.full(131.0, true, false));
    }

    #[test]
    fn slow_motion_wants_the_one_foe_and_waits_its_time() {
        let data = Data::default();
        let mut pace = FinisherPace::default();
        assert!(!(0..50).any(|_| pace.roll(&data, 0.0, false, false).slomo));
        assert!(!(0..50).any(|_| pace.roll(&data, 0.0, true, true).slomo));
        assert!((0..50).any(|_| pace.roll(&data, 0.0, true, false).slomo));
        pace.played(&data, 0.0, false, true);
        assert!(!(0..50).any(|_| pace.roll(&data, 20.0, true, false).slomo));
        assert!((0..50).any(|_| pace.roll(&data, 31.0, true, false).slomo));
    }
}

#[allow(clippy::too_many_arguments)]
#[cfg(test)]
mod reach_tests {
    use super::sword_reach;

    #[test]
    fn the_blade_reaches_further_only_past_a_walk() {
        let data = crate::gamedata::Data::default();
        // standing or walking: its 210 uu
        assert!((sword_reach(&data, 0.0) - 2.1).abs() < 1e-4);
        assert!((sword_reach(&data, 4.0) - 2.1).abs() < 1e-4);
        // sprinting at 540 uu/s: the factor 1.7, half of its growth, 283.5 uu
        assert!((sword_reach(&data, 5.4) - 2.835).abs() < 1e-3);
        // as fast as it goes: the factor's most, 1.5 over
        assert!((sword_reach(&data, 20.0) - 2.1 * 1.75).abs() < 1e-3);
    }
}

#[cfg(test)]
mod drama_tests {
    use super::drama_weight;

    #[test]
    fn a_dramatic_death_slows_in_holds_and_ends() {
        assert_eq!(drama_weight(0.0, 0.1, 2.0, 0.1), 0.0);
        assert!((drama_weight(0.05, 0.1, 2.0, 0.1) - 0.5).abs() < 1e-5);
        assert_eq!(drama_weight(1.0, 0.1, 2.0, 0.1), 1.0);
        assert!((drama_weight(2.05, 0.1, 2.0, 0.1) - 0.5).abs() < 1e-5);
        assert_eq!(drama_weight(2.2, 0.1, 2.0, 0.1), 0.0);
    }
}

#[cfg(test)]
mod side_tests {
    use super::*;

    #[test]
    fn a_blow_comes_from_ahead_behind_left_or_right() {
        // facing -Z (yaw 0)
        assert_eq!(side_of(Vec3::new(0.2, 1.0, -1.0), Vec3::ZERO, 0.0), 0);
        assert_eq!(side_of(Vec3::new(0.0, 0.0, 1.0), Vec3::ZERO, 0.0), 1);
        assert_eq!(side_of(Vec3::new(-1.0, 0.0, 0.3), Vec3::ZERO, 0.0), 2);
        assert_eq!(side_of(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO, 0.0), 3);
        // facing +X (a quarter turn right): what was to the right is ahead
        assert_eq!(side_of(Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO, -std::f32::consts::FRAC_PI_2), 0);
    }
}

#[cfg(test)]
mod pause_tests {
    use super::*;

    #[test]
    fn releasing_block_in_a_menu_does_not_end_a_chokehold() {
        let mut app = App::new();
        app.init_resource::<Time>().init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<crate::bindings::Bindings>().init_resource::<crate::kismet::ScriptSwitches>()
            .init_resource::<PlayerStats>().init_resource::<crate::gamedata::Attrs>()
            .init_resource::<crate::props::Held>().init_resource::<crate::carry::Carry>()
            .init_resource::<crate::possession::Possession>().init_resource::<crate::gameplay::HudMessages>()
            .insert_resource(crate::hud::Paused(true)).add_message::<NpcHit>()
            .add_systems(Update, chokehold);
        let target = app.world_mut().spawn_empty().id();
        let player = app.world_mut().spawn((Player {
            velocity: Vec3::ZERO, yaw: 0.0, pitch: 0.0, crouched: false, sprinting: false,
            grounded: true, lean: 0.0, noclip: false, eye_height: crate::player::STAND_EYE,
            locked: true, air_time: 0.0, spawn: Vec3::ZERO, mantle: None, step_timer: 0.0,
            fall_speed: 0.0, power_jump: 0.0, pull: Vec3::ZERO, air_peak: 0.0, speed_cap: 0.0, crawl: false, rise: false,
        }, Transform::IDENTITY, Choking { npc: target, t: 0.5, duration: 3.0, end: None, use_held: 0.0, yaw: 0.0 })).id();
        app.update();
        assert_eq!(app.world().get::<Choking>(player).map(|ch| ch.t), Some(0.5));
        assert!(app.world().get::<Player>(player).unwrap().locked);
        app.world_mut().resource_mut::<crate::hud::Paused>().0 = false;
        app.update();
        assert!(app.world().get::<Choking>(player).is_none());
        assert!(!app.world().get::<Player>(player).unwrap().locked);
    }
}

fn chokehold(
    mut commands: Commands,
    paused: Res<crate::hud::Paused>,
    switches: Res<crate::kismet::ScriptSwitches>,
    time: Res<Time>,
    bind: Res<crate::bindings::Bindings>,
    stats: Res<PlayerStats>,
    (attrs, held, mut carry, possession): (Res<crate::gamedata::Attrs>, Res<crate::props::Held>, ResMut<crate::carry::Carry>, Res<crate::possession::Possession>),
    mut hits: MessageWriter<NpcHit>,
    mut player: Query<(Entity, &Transform, &mut Player, Option<&mut Choking>), Without<Npc>>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    mut npcs: Query<(Entity, &mut Npc, &mut Transform), Without<Player>>,
) {
    if paused.0 { return; }
    let Ok((pe, pt, mut p, choking)) = player.single_mut() else { return };
    if stats.dead {
        return;
    }
    // (the scripts forbid it: `DisSeqAct_ToggleChoke`)
    if switches.0.choke_off && choking.is_none() {
        return;
    }
    if let Some(mut ch) = choking {
        let dt = time.delta_secs();
        ch.t += dt;
        // won or lost: its chain plays out; won, Use held lifts the body onto the shoulder
        match ch.end {
            Some(ChokeEnd::Win(w)) => {
                let w = w + dt;
                ch.end = Some(ChokeEnd::Win(w));
                ch.use_held = if bind.pressed(crate::bindings::Act::Use) { ch.use_held + dt } else { 0.0 };
                if ch.use_held >= AUTO_CARRY_HOLD {
                    carry.request = Some(ch.npc);
                    p.locked = false;
                    commands.entity(pe).remove::<Choking>();
                } else if w >= CHOKE_WIN {
                    p.locked = false;
                    commands.entity(pe).remove::<Choking>();
                }
                return;
            }
            Some(ChokeEnd::Lose(l)) => {
                ch.end = Some(ChokeEnd::Lose(l + dt));
                if l + dt >= CHOKE_LOSE {
                    p.locked = false;
                    commands.entity(pe).remove::<Choking>();
                }
                return;
            }
            None => {}
        }
        // the hold must be kept through its loop: let go then and the victim breaks free (both
        // held through the Lose chain)
        let in_loop = ch.t > CHOKE_IN;
        if in_loop && !bind.pressed(crate::bindings::Act::Block) && ch.t < ch.duration {
            if let Ok((_, mut npc, _)) = npcs.get_mut(ch.npc) {
                npc.mode = Mode::Combat;
                npc.alert = Alert::Combat;
                npc.awareness = 1.0;
                npc.stagger = CHOKE_LOSE_SLAVE;
                npc.gesture(24);
                npc.last_seen = Some(pt.translation);
            }
            ch.end = Some(ChokeEnd::Lose(0.0));
            return;
        }
        let target = ch.npc;
        // (held the way he took it, whichever way he looks: `crate::player::CHOKE_LOOK`)
        let fwd = Quat::from_rotation_y(ch.yaw) * Vec3::NEG_Z;
        if let Ok((_, mut npc, mut nt)) = npcs.get_mut(target) {
            // hold the victim in front of Corvo
            let want = pt.translation + fwd * 0.75;
            nt.translation = nt.translation.lerp(Vec3::new(want.x, nt.translation.y, want.z), 0.3);
            npc.yaw = ch.yaw;
            npc.mode = Mode::Choked;
            // won: the victim goes limp as the Win chain begins (its own Win clip), Corvo held
            // through his
            if ch.t >= ch.duration {
                hits.write(NpcHit { npc: target, damage: 0.0, kind: HitKind::Choke, from: pt.translation });
                ch.end = Some(ChokeEnd::Win(0.0));
            }
        } else {
            p.locked = false;
            commands.entity(pe).remove::<Choking>();
        }
        return;
    }
    // a nonlethal takedown: hold GBA_Block (Ctrl) behind an unaware enemy (the pickpocketing
    // prompt on Use stands beside it, as the original's do)
    if p.locked || held.busy() || carry.carrying() || possession.host.is_some() || !bind.just_pressed(crate::bindings::Act::Block) {
        return;
    }
    let Ok(cg) = cam.single() else { return };
    let eye = cg.translation();
    let fwd = cg.forward().as_vec3();
    let ro: Vec<(Entity, &Npc, &Transform)> = npcs.iter().map(|(e, n, t)| (e, n, t)).collect();
    let Some((e, d)) = nearest_target(eye, fwd, 1.7, 0.6, ro.iter().map(|(e, n, t)| (*e, *n, *t))) else { return };
    let _ = d;
    let Ok((_, mut npc, mut nt)) = npcs.get_mut(e) else { return };
    // from behind, or off balance; otherwise Ctrl just blocks
    let to_player = (pt.translation - nt.translation).with_y(0.0).normalize_or_zero();
    let behind = npc.forward().dot(to_player) < 0.0;
    let fighting = npc.mode == Mode::Combat && npc.sees_player;
    // (one Pull holds up: from any side)
    let held = npc.pulled.as_ref().is_some_and(|pl| pl.lifted);
    if npc.is_down() || npc.floored || npc.kind == crate::npc::Kind::Story || !held && ((fighting && ((npc.stagger <= 0.0 && !npc.open[1]) || !npc.arms.vulnerable[1])) || (!behind && !fighting && npc.alert != crate::npc::Alert::Unaware)) {
        return;
    }
    npc.mode = Mode::Choked;
    npc.attack_t = None;
    // (taken out of Pull's hold: down on his floor)
    if npc.pulled.take().is_some() {
        nt.translation.y = pt.translation.y - (crate::player::STAND_HALF + crate::player::RADIUS) + crate::npc::NPC_CENTER;
    }
    p.locked = true;
    // `ChokeTime` (Strong Arms shortens it) and the victim's In clip
    commands.entity(pe).insert(Choking { npc: e, t: 0.0, duration: attrs.choke_time.max(0.0) + CHOKE_IN, end: None, use_held: 0.0, yaw: p.yaw });
}

/// The assassination under way: the victim set where its clip has Corvo (its `anchor_jnt`
/// at the start: behind it, before it or at its side), Corvo held for his own clip.
#[allow(clippy::type_complexity)]
fn assassinating(
    mut commands: Commands,
    time: Res<Time>,
    mut player: Query<(Entity, &Transform, &mut Player, &mut Assassinating), Without<Npc>>,
    mut npcs: Query<(&mut Npc, &mut Transform, &crate::anim::Animator), Without<Player>>,
    mut arms: Query<&mut crate::anim::Animator, (With<crate::arms::ArmsRoot>, Without<Npc>)>,
    (mut tc, level, mut severs): (ResMut<crate::gameplay::TimeControl>, Option<Res<crate::level::LevelInfo>>, MessageWriter<crate::gore::SeverLimb>),
) {
    let Ok((pe, pt, mut p, mut a)) = player.single_mut() else {
        if tc.finisher != 1.0 {
            tc.finisher = 1.0;
            for mut anim in &mut arms {
                anim.time_scale = 1.0;
            }
        }
        return;
    };
    if a.len.is_none() {
        // (over at its clip's `DishonoredNotify_AnimStateExit`, Corvo free from its
        // `DisNotify_AnimStateUnlock`: a fast assassination's 0.89-1.09 s of its 1.43, as roshan's
        // r614/blink research found the actions end)
        let marks = arms.iter().next().zip(level.as_ref()).and_then(|(anim, l)| anim.lib.find(&a.master).map(|c| (anim.lib.duration(c), anim.lib.marks(&l.scene).remove(&c))));
        let len = marks.as_ref().map(|(d, m)| m.as_ref().and_then(|m| m.state_exit).filter(|x| *x > 0.1).unwrap_or(*d)).unwrap_or(1.6);
        a.unlock = marks.as_ref().and_then(|(_, m)| m.as_ref().and_then(|m| m.unlock)).filter(|u| *u > 0.1).unwrap_or(len).min(len);
        a.len = Some(len);
        if let Ok((mut npc, mut nt, anim)) = npcs.get_mut(a.npc) {
            // (taken out of Pull's hold: down on his floor)
            if npc.pulled.take().is_some() {
                nt.translation.y = pt.translation.y - (crate::player::STAND_HALF + crate::player::RADIUS) + crate::npc::NPC_CENTER;
            }
            // Corvo's place in the victim's frame (x right, z behind), turned so that place
            // lies where Corvo is, then the victim moved to put him there
            let anchor = anim.lib.find(&a.slave).and_then(|c| anim.lib.bone_start(c, "anchor_jnt"));
            if let Some(an) = anchor {
                let local = Vec3::new(an.z, 0.0, an.y);
                let to = (pt.translation - nt.translation).with_y(0.0);
                if local.length() > 0.05 && to.length() > 0.01 {
                    let ang = |v: Vec3| v.x.atan2(v.z);
                    let yaw = ang(to) - ang(local);
                    npc.yaw = yaw;
                    let at = pt.translation - Quat::from_rotation_y(yaw) * local;
                    debug!("assassination: anchor {an:?} corvo {:?} victim {:?} -> {:?} yaw {:.2}", pt.translation, nt.translation, at, yaw);
                    nt.translation = Vec3::new(at.x, nt.translation.y, at.z);
                    nt.rotation = Quat::from_rotation_y(yaw);
                }
            }
        }
        info!("assassination: {} ({len:.2} s)", a.master);
    }
    // the clip's slow motion where it has some: its `DisNotify_BendTime_Ranged` stretches (the
    // dramatic deaths') always, its `..AdrenalineBendTime..` ones (the finishers') for a Blood
    // Thirst kill or when the kill cam takes it; eased in and out
    let (mut player_k, mut world_k) = (1.0f32, 1.0f32);
    if let Some(level) = level.as_ref() {
        for b in level.scene.arm_bend.iter().filter(|b| b.clip.eq_ignore_ascii_case(&a.master) && (!b.adrenaline || a.adrenaline || a.slomo)) {
            let t = a.t - b.time;
            let w = if t < 0.0 || t > b.duration + b.fade_out {
                0.0
            } else if t < b.fade_in {
                t / b.fade_in.max(1e-3)
            } else if t > b.duration {
                1.0 - (t - b.duration) / b.fade_out.max(1e-3)
            } else {
                1.0
            };
            player_k = player_k.min(1.0 + (b.player - 1.0) * w);
            world_k = world_k.min(1.0 + (b.world - 1.0) * w);
        }
    }
    tc.finisher = world_k.max(0.01);
    for mut anim in &mut arms {
        anim.time_scale = player_k.max(0.01);
    }
    let t0 = a.t;
    a.t += time.delta_secs() * player_k.max(0.01);
    a.real += time.delta_secs();
    // the victim's clip severs a limb as it passes its notify (the beheadings')
    if let Some(level) = level.as_ref() {
        for s in level.scene.npc_severs.iter().filter(|s| s.clip.eq_ignore_ascii_case(&a.slave) && s.time > t0 && s.time <= a.t) {
            severs.write(crate::gore::SeverLimb { npc: a.npc, bone: s.bone.clone(), impulse: s.impulse, eaten: false, hide: false });
        }
    }
    // (free: his own again, the clip playing on)
    if a.t >= a.unlock {
        if p.locked {
            p.locked = false;
            if std::env::var_os("DH_MELEE_LOG").is_some() {
                info!("assassination: Corvo free at {:.2} s of {}", a.t, a.master);
            }
        }
    } else {
        p.velocity = Vec3::ZERO;
    }
    if a.t >= a.len.unwrap_or(1.6) {
        info!("{} done: {:.2} s of clip in {:.2} s", a.master, a.t, a.real);
        p.locked = false;
        tc.finisher = 1.0;
        for mut anim in &mut arms {
            anim.time_scale = 1.0;
        }
        commands.entity(pe).remove::<Assassinating>();
    }
}

/// Whether anyone else is fighting Corvo nearby (the kill cam favours the last foe).
fn others_fighting(npcs: &Query<(Entity, &mut Npc, &Transform), Without<Player>>, except: Entity, at: Vec3) -> bool {
    npcs.iter().any(|(e, n, t)| e != except && !n.is_down() && n.mode == Mode::Combat && t.translation.distance(at) < 25.0)
}

#[allow(clippy::too_many_arguments)]
fn receive_hits(
    mut hits: MessageReader<PlayerHit>,
    mut stagger: MessageWriter<NpcStagger>,
    mut noise: MessageWriter<Noise>,
    mut stats: ResMut<PlayerStats>,
    mut player: Query<(&Transform, &mut Player, &mut Sword)>,
    mut sfx: MessageWriter<crate::audio::PostEvent>,
    (mut versus, mut npcs, cam): (ResMut<Versus>, Query<(&mut Npc, &Transform), Without<Player>>, Query<&GlobalTransform, With<PlayerCamera>>),
    attrs: Res<crate::gamedata::Attrs>,
    (mut fx, level, mut shake): (MessageWriter<crate::particles::SpawnEffect>, Option<Res<crate::level::LevelInfo>>, MessageWriter<crate::player::ShakeCamera>),
    (pull, mut shielded, zone): (Option<Res<crate::pull::PullAim>>, MessageWriter<NpcHit>, Res<crate::arms::ParryZone>),
    (data, mut aim): (Res<crate::gamedata::Data>, ResMut<crate::aim::Aim>),
) {
    use crate::audio::PostEvent;
    let Ok((pt, mut p, mut sword)) = player.single_mut() else { return };
    let big_hit_vulnerable = data.pawn("combat.m_fVulnerableTime_BigHit", 2.5);
    let fwd = cam.single().map(|c| c.forward().as_vec3()).unwrap_or(Vec3::NEG_Z);
    // (the one Pull holds up before him: his shield)
    let shield = pull.as_ref().and_then(|a| a.shield()).filter(|e| npcs.get(*e).is_ok_and(|(n, _)| n.pulled.as_ref().is_some_and(|pl| pl.lifted) && !n.is_down()));
    for h in hits.read() {
        if stats.dead {
            continue;
        }
        // a blow or a shot from the side the one held up stands on strikes it instead
        // (`ePlayerStat_DamageTakenByPullLiftShield`): within its width of the line to him
        if let Some(se) = shield.filter(|se| *se != h.npc && h.damage > 0.0 && !h.push) {
            if let Ok((_, st)) = npcs.get(se) {
                if crate::pull::shields(pt.translation, h.from, st.translation) {
                    shielded.write(NpcHit { npc: se, damage: h.damage, kind: HitKind::ByOthers, from: h.from });
                    *stats.counters.entry("ePlayerStat_DamageTakenByPullLiftShield".to_string()).or_default() += h.damage.round().max(1.0) as u32;
                    if !h.missile {
                        sfx.write(PostEvent::named("Snd_Imp_Sword_on_Body_cue_ak", Some(st.translation + Vec3::Y * 0.3)));
                    }
                    continue;
                }
            }
        }
        // locked with another: its blows wait
        if versus.npc.is_some() && versus.npc != Some(h.npc) {
            continue;
        }
        // Corvo's own blow about to land: the blades lock
        if !h.kick && !h.push && !h.unblockable && versus.npc.is_none() && sword.swing > 0.0 && !sword.hit_done && PLAYER_HIT - sword.swing < VERSUS_ZONE {
            if let Ok((mut npc, nt)) = npcs.get_mut(h.npc) {
                if can_lock(&npc, nt, pt.translation, fwd, |d| d.abs() < 0.1) {
                    sword.hit_done = true;
                    let at = nt.translation + Vec3::Y;
                    lock_blades(&mut versus, h.npc, &mut npc, at, &mut sfx, &mut noise);
                    continue;
                }
            }
        }
        // a shove out of someone's way
        if h.push {
            p.velocity += (pt.translation - h.from).with_y(0.0).normalize_or_zero() * 3.5;
            continue;
        }
        // a kick: the block broken, Corvo shoved back
        if h.kick {
            let away = (pt.translation - h.from).with_y(0.0).normalize_or_zero();
            p.velocity += away * 5.0;
            sword.blocking = false;
            sword.recoil = 0.8;
            stats.hit_from = Some(h.from);
            stats.blow = (stats.blow.0.wrapping_add(1), side_of(h.from, pt.translation, p.yaw));
            sfx.write(PostEvent::named("Snd_Imp_Fist_on_Body_cue_ak", None));
            noise.write(Noise { corvo: false, pos: pt.translation, radius: 15.0, kind: NoiseKind::Help });
            continue;
        }
        let fwd = Quat::from_rotation_y(p.yaw) * Vec3::NEG_Z;
        let to_npc = (h.from - pt.translation).with_y(0.0).normalize_or_zero();
        // the block's reach (`Twk_Inv_SwordCorvo`'s `m_fBlockAngle` 50 degrees); a perfect parry
        // is a block begun within `m_fTapForPerfectParryWindow` (0.2 s) of the blow, or while its
        // clip's `DisNotify_BlockParryZone` lasts (0.431 s), as roshan's r614/blink research found
        let facing = fwd.dot(to_npc) > 50f32.to_radians().cos();
        // (and up and down, `m_fBlockAngle_Vertical_Up` 30 and `_Down` 50 degrees off the view's
        // pitch, as roshan's r614/blink research found the cone: the blow's height his attacker's
        // chest, our reading)
        let eye = cam.single().map(|c| c.translation()).unwrap_or(pt.translation);
        let to_blow = h.from + Vec3::Y * 0.4 - eye;
        let off = to_blow.y.atan2(to_blow.with_y(0.0).length().max(1e-3)) - p.pitch;
        let facing = facing && (-BLOCK_VERTICAL.1..=BLOCK_VERTICAL.0).contains(&off);
        if sword.blocking && facing && !h.unblockable {
            noise.write(Noise { corvo: true, pos: pt.translation, radius: 8.0, kind: NoiseKind::Threatening });
            shake.write(crate::player::ShakeCamera(h.damage * CAM_SHAKE_BLOCK_SCALE));
            sfx.write(PostEvent::named("Snd_Imp_Sword_vs_Sword_ak", None));
            crate::rumble::play("contact.Sword.Sword.struck");
            // (the blades' sparks where they meet)
            if let Some(level) = level.as_ref() {
                crate::impacts::spawn(&mut fx, &level.scene, crate::impacts::SWORD, "Sword", pt.translation + Vec3::Y * 1.45 + to_npc * 0.7, -to_npc);
            }
            // (a tap parry forces a plain block for 0.3 s after: `DishonoredPlayerPawn`'s
            // block handler, as roshan's r614/blink research reads it)
            let perfect = sword.block_t < zone.0.unwrap_or(0.0).max(0.2) && sword.forced_block <= 0.0;
            if std::env::var_os("DH_MELEE_LOG").is_some() {
                info!("melee: Corvo blocks {:.2} s into his block (parry zone {:?}): {}", sword.block_t, zone.0, if perfect { "parried" } else { "plain block" });
            }
            if perfect {
                stagger.write(NpcStagger { npc: h.npc, secs: 1.8, parried: true });
                sword.parry_flash = 0.25;
                sword.forced_block = 0.3;
                // (Blood Thirst: a won parry's adrenaline, `Twk_Inv_SwordCorvo`'s
                // `m_fAdrenalineAddedParryWin`, as roshan's r614/blink research found the blocker given it)
                if stats.power("BloodThirsty") > 0 {
                    stats.gain_adrenaline(PARRY_ADRENALINE);
                }
                stats.trackers.hints.push(crate::tutorials::Hint::Blocked(true));
            } else {
                stagger.write(NpcStagger { npc: h.npc, secs: 0.5, parried: false });
                sword.recoil = 0.25;
                // (pushed back by the blow; before, he stood fast)
                let push = BLOCK_KNOCKBACK.0 + rand::random::<f32>() * (BLOCK_KNOCKBACK.1 - BLOCK_KNOCKBACK.0);
                p.velocity -= to_npc * push;
                if std::env::var_os("DH_MELEE_LOG").is_some() {
                    info!("melee: the blocked blow pushes Corvo back at {push:.1} m/s from {:.2}", pt.translation);
                }
                stats.trackers.hints.push(crate::tutorials::Hint::Blocked(false));
            }
            continue;
        }
        // (a blow he might have blocked: the block tutorial's count)
        if !h.missile && !h.unblockable {
            stats.trackers.hints.push(crate::tutorials::Hint::BlockMissed);
        }
        let plague = npcs.get(h.npc).is_ok_and(|(n, _)| n.pawn.to_ascii_lowercase().contains("weeper"));
        let mut damage = if plague { (h.damage - attrs.plague_damage_reduction).max(0.0) } else { h.damage };
        // a blow from behind his view halves (`DishonoredPlayerPawn.m_fOffscreenMeleeDamageReduction`
        // 0.5 on every difficulty; at least 1: found by roshan's r614/blink research)
        if damage > 0.0 && fwd.dot(h.from - pt.translation) < 0.0 {
            damage = (damage * (1.0 - 0.5)).round().max(1.0);
        }
        if damage <= 0.0 {
            continue;
        }
        if plague {
            stats.mana = (stats.mana + attrs.plague_mana).min(stats.max_mana);
            stats.mana_cap = stats.mana_cap.max(stats.mana);
        } else {
            damage = attrs.armored(damage);
        }
        stats.take_damage(damage);
        stats.damage_flash = 1.0;
        stats.hit_from = Some(h.from);
        // (the contact system's rumble for the one struck: a blade's, or a thing thrown)
        crate::rumble::play(if h.missile { "contact.DishonoredGameContent.Body.struck" } else { "contact.Weapon.Body.struck" });
        stats.blow = (stats.blow.0.wrapping_add(1), side_of(h.from, pt.translation, p.yaw));
        // his view flinches away from the blow (his combat tweak's `m_fMinHitReact_Camera` 400 to
        // `m_fMaxHitReact_Camera` 700 by its damage from `m_HitReact_Min_Damage` 1 to
        // `_High_Damage` 10, `m_fHitReactRandomness` 0.3 about it; read as rotator units, our
        // reading); before, only the arms and the screen's edges showed it
        {
            let v = |k: &str, d: f32| data.pawn(&format!("combat.{k}"), d);
            let (lo, hi) = (v("m_HitReact_Min_Damage", 1.0), v("m_HitReact_High_Damage", 10.0));
            let k = ((damage - lo) / (hi - lo).max(1e-3)).clamp(0.0, 1.0);
            let units = v("m_fMinHitReact_Camera", 400.0) + (v("m_fMaxHitReact_Camera", 700.0) - v("m_fMinHitReact_Camera", 400.0)) * k;
            let jitter = 1.0 + (rand::random::<f32>() * 2.0 - 1.0) * v("m_fHitReactRandomness", 0.3);
            let to = (h.from - pt.translation).with_y(0.0).normalize_or_zero();
            let right = Vec3::new(p.yaw.cos(), 0.0, -p.yaw.sin());
            aim.flinch(Vec2::new(to.dot(right), to.dot(fwd)), units * jitter * std::f32::consts::TAU / 65536.0);
            if std::env::var_os("DH_MELEE_LOG").is_some() {
                info!("melee: the blow ({damage:.0}) flinches his view {:.1} degrees", units * jitter * 360.0 / 65536.0);
            }
        }
        if !h.missile {
            sfx.write(PostEvent::named("Snd_Imp_Sword_on_Body_cue_ak", None));
        }
        // a big blow leaves him reeling (`m_fVulnerableTime_BigHit_Dizzy` 0.9 s: no blocking),
        // knocked back a step
        if h.big {
            stats.vulnerable = stats.vulnerable.max(big_hit_vulnerable);
            sword.recoil = sword.recoil.max(0.9);
            sword.blocking = false;
            p.velocity += (pt.translation - h.from).with_y(0.0).normalize_or_zero() * 3.0;
        }
        if stats.health <= 0.0 {
            stats.dead = true;
            sfx.write(PostEvent::named("Snd_VO_Bark_P_Death_cue_ak", None));
            sfx.write(PostEvent::named("VS_Death_Jingle", None));
        } else {
            let bark = if h.damage >= 30.0 { "Snd_VO_Bark_Player_Pain_Big" } else { "Snd_VO_Bark_Player_Pain_low_cue_ak" };
            sfx.write(PostEvent::named(bark, None));
        }
    }
}

/// Corvo's vulnerable spell after a big blow or a knockdown: the distance fully blurred and the
/// world half greyed (his combat tweak's `m_VulnerableTime_PpOverride`: `m_FarBlurAmount` 1,
/// `m_PostDesaturation` 0.5, over the class's), for its `m_fVulnerableTime_BigHit` (2.5 s) or
/// `_Knockdown` (2 s), blending in and out at `m_fVulnerableTime_BlendSpeed` (2 a second).
fn vulnerable_post(time: Res<Time>, mut stats: ResMut<PlayerStats>, data: Res<crate::gamedata::Data>, mut post: ResMut<crate::postfx::PowerPost>) {
    use crate::postfx::{PostLayer, PowerPost};
    if stats.vulnerable > 0.0 {
        stats.vulnerable = if stats.dead { 0.0 } else { (stats.vulnerable - time.delta_secs()).max(0.0) };
    }
    let on = stats.vulnerable > 0.0;
    if on == post.layers.contains_key(&PowerPost::VULNERABLE) {
        return;
    }
    let blend = 1.0 / data.pawn("combat.m_fVulnerableTime_BlendSpeed", 2.0).max(0.1);
    let layer = on.then(|| PostLayer { fields: crate::postfx::uber_fields(&data.0.pawn, "vulnerable."), fade_in: blend, fade_out: blend });
    if std::env::var_os("DH_MELEE_LOG").is_some() {
        info!("vulnerable: {} {:?}", if on { "on" } else { "off" }, layer.as_ref().map(|l| &l.fields));
    }
    post.set(PowerPost::VULNERABLE, layer);
}

pub fn animate_view_model(
    time: Res<Time>,
    stats: Res<PlayerStats>,
    possession: Res<crate::possession::Possession>,
    player: Query<(&Player, &Sword, Option<&Choking>)>,
    mut vm: Query<(&mut Transform, &mut Visibility), With<ViewModel>>,
    peek: Res<crate::keyhole::Peek>,
    cine: Res<crate::script_world::Cinematic>,
) {
    let Ok((p, sword, choking)) = player.single() else { return };
    let Ok((mut t, mut vis)) = vm.single_mut() else { return };
    *vis = if stats.dead || p.noclip || choking.is_some() || possession.host.is_some() || peek.at.is_some() || cine.hides_player() { Visibility::Hidden } else { Visibility::Inherited };
    let base = Vec3::new(0.24, -0.21, -0.42);
    let bob_speed = Vec3::new(p.velocity.x, 0.0, p.velocity.z).length();
    let tsec = time.elapsed_secs();
    let bob = Vec3::new((tsec * 7.0).sin() * 0.008, ((tsec * 14.0).sin() * 0.006).abs(), 0.0) * (bob_speed / 3.0).min(1.5);
    let mut rot = Quat::IDENTITY;
    let mut pos = base + bob;
    if sword.swing > 0.0 {
        let s = sword.swing;
        let (yaw, pitch, fwd) = if s < 0.08 {
            let k = s / 0.08;
            (0.7 * k, 0.3 * k, 0.0)
        } else {
            let k = ((s - 0.08) / 0.2).min(1.0);
            let k = 1.0 - (1.0 - k) * (1.0 - k);
            (0.7 - 1.9 * k, 0.3 - 0.7 * k, -0.12 * (1.0 - (k - 0.5).abs() * 2.0))
        };
        rot = Quat::from_rotation_y(yaw * sword.swing_dir) * Quat::from_rotation_z(pitch * sword.swing_dir);
        pos += Vec3::new(-0.05, 0.03, fwd);
    } else if sword.blocking {
        rot = Quat::from_rotation_z(1.2) * Quat::from_rotation_y(0.3);
        pos = Vec3::new(0.05, -0.12, -0.40);
    }
    if sword.recoil > 0.0 {
        pos += Vec3::new(0.0, 0.02, 0.06) * (sword.recoil / 0.3);
    }
    t.translation = t.translation.lerp(pos, 0.5);
    t.rotation = t.rotation.slerp(rot, 0.45);
}

#[cfg(test)]
mod crush_tests {
    use super::*;

    #[test]
    fn he_lands_on_a_head_and_not_beside_it() {
        let middle = Vec3::new(2.0, 1.0, 3.0);
        assert!(lands_on(middle + Vec3::Y * 0.9, middle));
        assert!(!lands_on(middle + Vec3::new(0.8, 0.9, 0.0), middle));
        assert!(!lands_on(middle + Vec3::Y * 2.0, middle), "still above it");
        assert!(!lands_on(middle - Vec3::Y * 0.9, middle), "on its floor");
    }
}
