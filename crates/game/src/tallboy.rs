//! Tallboys' arrows (`NPCFireBow_1`, as roshan's r614/blink research decoded the bow): a
//! loosed arrow is a projectile, not a hit roll. One meant to hit is aimed at the ground under
//! Corvo, leading him, on the arc that reaches it (2000 uu/s, gravity halved); one meant to miss
//! turns aside, up to `m_fCheatAngleDeviation` (30 degrees). It bursts where it first strikes
//! (`TallboyArrowExplosion_Twk`: 40 within 1 m, nothing at 5 m), the world, a character or
//! Corvo; nothing flies past its life.

use crate::gameplay::{HitKind, PlayerStats};
use crate::level::{GameAssets, GROUP_PROP, GROUP_SHOT};
use crate::npc::Npc;
use crate::player::Player;
use crate::GameState;
use bevy::prelude::*;
use bevy_rapier3d::prelude::*;

pub struct TallboyPlugin;

impl Plugin for TallboyPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<TallboyShot>().add_systems(Update, (loose, fly).chain().run_if(in_state(GameState::InGame)));
    }
}

/// A tallboy looses an arrow at Corvo (meant to hit him, or to miss).
#[derive(Message, Clone, Copy)]
pub struct TallboyShot {
    pub from: Vec3,
    pub at: Vec3,
    pub hit: bool,
    pub source: Entity,
    /// a plain bolt, not an arrow that bursts (an assassin's wrist bow)
    pub bolt: Option<Bolt>,
}

/// A plain bolt: its damage, its speed (m/s), and how far a miss turns aside at most (degrees).
#[derive(Clone, Copy)]
pub struct Bolt {
    damage: f32,
    speed: f32,
    miss: f32,
    /// the scripts': straight to its point, and left standing where it strikes; a flare
    scripted: bool,
    flare: bool,
}

impl Bolt {
    /// As its bow looses it (an assassin's, where that says nothing).
    pub fn of(damage: f32, bow: &dhcook::format::FireContext) -> Bolt {
        let or = |v: f32, d: f32| if v > 0.0 { v } else { d };
        Bolt { damage, speed: or(bow.speed, BOLT_SPEED), miss: or(bow.miss_angle, BOLT_MISS), scripted: false, flare: false }
    }

    /// One the level's scripts fire (`DisSeqAct_FireProjectile`).
    pub fn scripted(damage: f32, speed: f32, flare: bool) -> Bolt {
        Bolt { damage, speed: speed.max(0.1), miss: 0.0, scripted: true, flare }
    }
}

#[derive(Component)]
pub(crate) struct Arrow {
    vel: Vec3,
    life: f32,
    source: Entity,
    bolt: Option<f32>,
    /// what it falls by (m/s2), where it was loosed, and whether it stands in a wall
    gravity: f32,
    loosed: Vec3,
    stuck: bool,
    /// left standing where it strikes (the scripts'), and a flare
    stays: bool,
    flare: bool,
}

impl Arrow {
    /// Turned along a Wind Blast: back the way the blast goes, its bow's tallboy no longer
    /// spared.
    pub(crate) fn blown(&mut self, dir: Vec3) {
        if self.stuck {
            return;
        }
        self.vel = dir * self.vel.length().max(SPEED);
        self.source = Entity::PLACEHOLDER;
    }
}

/// The arrow's speed (m/s: 2000 uu/s) and how much of gravity takes it.
const SPEED: f32 = 20.0;
/// The danger zone an arrow lays along its way (`TallboyExplosiveArrow_twk`:
/// `m_fDangerCapsuleRadius` 2000 uu, `m_fDangerCapsuleProjectionTime` and `_LifeTime` 2 s).
const DANGER_RADIUS: f32 = 20.0;
const DANGER_AHEAD: f32 = 2.0;
const GRAVITY: f32 = 9.81 * 0.5;
/// The most a miss turns aside (`m_fCheatAngleDeviation`).
const MISS: f32 = 30.0;
/// How deep a bolt's head goes past a bone (m, our reading).
const IN_BODY: f32 = 0.1;
/// How near a bone of a body lying dead a scripts' bolt strikes it (m).
const BODY_DEPTH: f32 = 0.14;
/// An assassin's bolt (`Twk_Inv_AssassinHand`'s `DisTweaks_NPCFireBow`): its speed
/// (`m_fProjectileSpeed`, 4000 uu/s), the most a miss turns aside, and how long it stands where it
/// struck (s, as Corvo's do).
const BOLT_SPEED: f32 = 40.0;
const BOLT_MISS: f32 = 50.0;
const BOLT_STUCK: f32 = 5.0;
/// The burst (`TallboyArrowExplosion_Twk`): damage, full within, nothing past (m).
const BLAST: (f32, f32, f32) = (40.0, 1.0, 5.0);
/// How far under Corvo it looks for the ground to aim at (3 m: 300 uu).
const GROUND: f32 = 3.0;

/// The launch direction from `from` that brings an arrow at `SPEED` down on `to` (the low arc),
/// else straight at it raised to 45 degrees.
pub fn aim(from: Vec3, to: Vec3) -> Vec3 {
    arc(from, to, SPEED, GRAVITY)
}

/// The same for any speed and fall.
fn arc(from: Vec3, to: Vec3, speed: f32, gravity: f32) -> Vec3 {
    let d = to - from;
    let flat = d.with_y(0.0);
    let x = flat.length().max(0.01);
    let y = d.y;
    let v2 = speed * speed;
    let disc = v2 * v2 - gravity * (gravity * x * x + 2.0 * y * v2);
    let pitch = if disc >= 0.0 { ((v2 - disc.sqrt()) / (gravity * x)).atan() } else { std::f32::consts::FRAC_PI_4 };
    let h = flat / x;
    (h * pitch.cos() + Vec3::Y * pitch.sin()).normalize_or(Vec3::NEG_Z)
}

fn loose(
    mut commands: Commands,
    mut shots: MessageReader<TallboyShot>,
    rapier: ReadRapierContext,
    player: Query<&Player>,
    assets: Option<Res<GameAssets>>,
    data: Res<crate::gamedata::Data>,
    mut fx: MessageWriter<crate::particles::SpawnEffect>,
) {
    let Ok(ctx) = rapier.single() else { return };
    // (a bolt falls as Corvo's do: `Twk_Proj_Arrow`'s `m_fGravityMultiplier` of the world's)
    let fall = data.pawn("world.DefaultGravityZ", -1500.0).abs() * 0.01 * data.pawn("arrow.m_fGravityMultiplier", 1.3).max(0.01);
    let ground = QueryFilter::default().exclude_sensors().groups(CollisionGroups::new(Group::ALL, GROUP_SHOT | GROUP_PROP));
    let lead = player.single().map(|p| p.velocity.with_y(0.0)).unwrap_or(Vec3::ZERO);
    for s in shots.read() {
        // (its sound is the loosing clip's cue, `Empty_Bow_Fire`, a bolt's `Sword_RangedAttack`'s:
        // `npc.rs`)
        // (a flare falls less: `Twk_Proj_Arrow_Flare`'s own multiplier)
        let flare_fall = fall / data.pawn("arrow.m_fGravityMultiplier", 1.3).max(0.01) * data.pawn("arrow_flare.m_fGravityMultiplier", 0.5).max(0.01);
        let (speed, gravity) = s.bolt.map_or((SPEED, GRAVITY), |b| (b.speed, if b.flare { flare_fall } else { fall }));
        let dir = if s.bolt.is_some_and(|b| b.scripted) {
            arc(s.from, s.at, speed, gravity)
        } else if let Some(b) = s.bolt {
            // (at his chest, where he will be as it comes)
            let chest = s.at + Vec3::Y * 0.2;
            let at = arc(s.from, chest + lead * (chest.distance(s.from) / speed), speed, gravity);
            if s.hit { at } else { Quat::from_rotation_y((rand::random::<f32>() * 2.0 - 1.0) * b.miss.to_radians()) * at }
        } else if s.hit {
            // the ground under him, where he will be as it comes down
            let floor = ctx.cast_ray(s.at, Vec3::NEG_Y, GROUND, true, ground).map(|(_, t)| s.at - Vec3::Y * t).unwrap_or(s.at - Vec3::Y * 0.9);
            let flight = (floor - s.from).with_y(0.0).length() / SPEED;
            aim(s.from, floor + lead * flight)
        } else {
            let a = (rand::random::<f32>() * 2.0 - 1.0) * MISS.to_radians();
            Quat::from_rotation_y(a) * aim(s.from, s.at)
        };
        let mut e = commands.spawn((Arrow { vel: dir * speed, life: 6.0, source: s.source, bolt: s.bolt.map(|b| b.damage), gravity, loosed: s.from, stuck: false, stays: s.bolt.is_some_and(|b| b.scripted), flare: s.bolt.is_some_and(|b| b.flare) }, Transform::from_translation(s.from).looking_to(dir, Vec3::Y), Visibility::default(), DespawnOnExit(GameState::InGame)));
        // (the bolt's model stands in for its arrow)
        crate::powers::projectile_model(&mut e, assets.as_deref(), HitKind::Bolt);
        if s.bolt.is_some_and(|b| b.flare) {
            fx.write(crate::particles::SpawnEffect { follow: Some(e.id()), secs: 6.0, ..crate::particles::SpawnEffect::at("flare_trail", Vec3::ZERO) });
        }
    }
}

#[allow(clippy::type_complexity)]
fn fly(
    mut commands: Commands,
    time: Res<Time>,
    tc: Res<crate::gameplay::TimeControl>,
    rapier: ReadRapierContext,
    mut arrows: Query<(Entity, &mut Arrow, &mut Transform)>,
    player: Query<(&Transform, &Player), Without<Arrow>>,
    npcs: Query<(Entity, &Npc, &Transform), Without<Arrow>>,
    stats: Res<PlayerStats>,
    mut blasts: MessageWriter<crate::gadgets::Explosion>,
    mut zones: ResMut<crate::danger::DangerZones>,
    (rigs, joints, assets): (Query<(Entity, &Npc, &crate::npc::NpcRig)>, Query<&GlobalTransform>, Option<Res<GameAssets>>),
    (mut hits, mut npc_hits, mut fx, surfaces, level): (
        MessageWriter<crate::gameplay::PlayerHit>,
        MessageWriter<crate::gameplay::NpcHit>,
        MessageWriter<crate::particles::SpawnEffect>,
        Query<&crate::footsteps::ColliderSurfaces>,
        Option<Res<crate::level::LevelInfo>>,
    ),
) {
    let dt = time.delta_secs() * tc.projectile_scale();
    let Ok(ctx) = rapier.single() else { return };
    let walls = QueryFilter::default().exclude_sensors().groups(CollisionGroups::new(Group::ALL, GROUP_SHOT | GROUP_PROP));
    let pp = player.single().ok().map(|(t, p)| (t.translation, p.body()));
    for (e, mut a, mut t) in &mut arrows {
        a.life -= dt;
        if a.life <= 0.0 {
            commands.entity(e).despawn();
            continue;
        }
        // in flight, the danger zone along its next while (`danger`: the arrow's tick 0x00C54F00,
        // `TallboyExplosiveArrow_twk`'s capsule 2000 uu across 2 s of its path, lasting 2 s)
        if a.stuck {
            continue;
        }
        if dt > 0.0 && a.bolt.is_none() {
            let ahead = t.translation + a.vel * DANGER_AHEAD - Vec3::Y * (0.5 * GRAVITY * DANGER_AHEAD * DANGER_AHEAD);
            zones.capsule(e, DANGER_AHEAD, t.translation, ahead, DANGER_RADIUS);
        }
        a.vel.y -= a.gravity * dt;
        let step = a.vel * dt;
        let len = step.length();
        if len <= 0.0 {
            continue;
        }
        let from = t.translation;
        let dir = step / len;
        let wall = ctx.cast_ray_and_get_normal(from, dir, len, true, walls);
        let mut nearest = wall.as_ref().map(|(_, h)| h.time_of_impact).unwrap_or(len);
        let mut hit = wall.map(|(_, h)| from + dir * h.time_of_impact + h.normal * 0.1);
        // (whom it met first: a character, or Corvo)
        let (mut who, mut corvo) = (None, false);
        for (ne, n, nt) in &npcs {
            if ne == a.source || n.is_down() {
                continue;
            }
            if let Some(d) = crate::krust::capsule_ray_hit(from, dir, nearest, n.near_middle(nt.translation, from), crate::npc::NPC_HALF, crate::npc::NPC_RADIUS + 0.05) {
                nearest = d;
                hit = Some(from + dir * d);
                who = Some(ne);
            }
        }
        if let Some((p, body)) = pp.filter(|_| !stats.dead) {
            if let Some(d) = crate::krust::capsule_ray_hit(from, dir, nearest, p, body.half(), body.radius() + 0.05) {
                hit = Some(from + dir * d);
                corvo = true;
            }
        }
        // (the scripts' stand in the dead the level lays out: the overseers of the flooded streets)
        if a.stays {
            let body = rigs
                .iter()
                .filter(|(_, n, _)| n.is_down())
                .flat_map(|(ne, _, r)| (0..r.len()).filter_map(move |i| Some((ne, i, r.joint_at(i)?))))
                .filter_map(|(ne, i, j)| Some((ne, i, *joints.get(j).ok()?)))
                .filter_map(|(ne, i, g)| {
                    let along = (g.translation() - from).dot(dir);
                    let near = (0.0..=nearest).contains(&along) && (from + dir * along).distance(g.translation()) < BODY_DEPTH;
                    near.then_some((along, (ne, i, g)))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((d, bone)) = body {
                if std::env::var_os("DH_NPC_LOG").is_some() {
                    info!("bolt stands in a body at {:.1}, {:.1} m on", from + dir * d, a.loosed.distance(from + dir * d));
                }
                // (its head in to the bone, its shaft out where it came in)
                t.translation = from + dir * (d + IN_BODY - crate::powers::BOLT_DEPTH);
                if !a.flare {
                    crate::powers::settle_bolt(&mut commands, assets.as_deref(), *t, Some(bone));
                    commands.entity(e).despawn();
                    continue;
                }
                a.stuck = true;
                a.life = f32::INFINITY;
                continue;
            }
        }
        if let (Some(at), Some(damage)) = (hit, a.bolt) {
            if std::env::var_os("DH_NPC_LOG").is_some() {
                let what = if corvo { "Corvo" } else if who.is_some() { "another" } else { "the world" };
                info!("bolt strikes {what} at {at:.1}, {:.1} m on", a.loosed.distance(at));
            }
            if corvo {
                hits.write(crate::gameplay::PlayerHit { npc: a.source, from: a.loosed, damage, kick: false, big: false, push: false, unblockable: false, missile: false });
            } else if let Some(npc) = who {
                npc_hits.write(crate::gameplay::NpcHit { npc, damage, kind: HitKind::ByOthers, from: a.loosed });
            } else {
                if let (Some(level), Some((_, toi, surface, normal))) = (level.as_ref(), crate::footsteps::ray_surface_normal(&ctx, &surfaces, from, dir, len + 0.1, walls)) {
                    crate::impacts::spawn(&mut fx, &level.scene, crate::impacts::ARROW, crate::impacts::struck(surface), from + dir * toi, normal);
                }
                t.translation = from + dir * nearest;
                if a.stays && !a.flare {
                    crate::powers::settle_bolt(&mut commands, assets.as_deref(), *t, None);
                    commands.entity(e).despawn();
                    continue;
                }
                a.stuck = true;
                a.life = if a.stays { f32::INFINITY } else { BOLT_STUCK };
                continue;
            }
            commands.entity(e).despawn();
            continue;
        }
        match hit {
            Some(at) => {
                info!("tallboy arrow bursts at {at:.2}{}", pp.map(|(p, _)| format!(", {:.1} m from Corvo", p.distance(at))).unwrap_or_default());
                blasts.write(crate::gadgets::Explosion { at: at - dir * 0.1, radius: BLAST.2, full: BLAST.1, damage: BLAST.0, effect: "grenade", player: Some([BLAST.2, BLAST.1]), kind: HitKind::EnemyExplosion, silent: false });
                commands.entity(e).despawn();
            }
            None => {
                t.translation = from + step;
                t.look_to(a.vel.normalize_or(Vec3::NEG_Z), Vec3::Y);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arc_comes_down_on_its_target() {
        let from = Vec3::new(0.0, 3.0, 0.0);
        let to = Vec3::new(12.0, 0.0, 5.0);
        let dir = aim(from, to);
        // fly it in small steps and see where it crosses the target's height
        let (mut p, mut v) = (from, dir * SPEED);
        for _ in 0..4000 {
            v.y -= GRAVITY * 0.001;
            p += v * 0.001;
            if p.y <= to.y && v.y < 0.0 {
                break;
            }
        }
        assert!(p.with_y(0.0).distance(to.with_y(0.0)) < 0.3, "{p:?}");
    }
}
