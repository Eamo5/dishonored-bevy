//! Physics props and breakables: the levels' `DishonoredMovable`s (bottles, pans, cups,
//! chairs) fall, roll and get knocked about; the light ones Corvo can pick up ([Use]), drop
//! ([Use]) and throw ([Attack]). Their knocks sound and carry as the contact system says
//! (`Dis_ContactSystem`: the prop's contact type against the world or a body: the sound, the
//! effect, how far the AI hear it), and a hard enough one (`m_fMinSpeedToBeDamaged`, thrown;
//! `...OnDrop`, dropped) breaks them (`m_Steps`: the sound, the AI noise, the effect, the
//! pieces). The breakables in the way (`DishonoredBreakableNavBlock`: crates, boarded
//! passages) stay put until blades, bolts, bullets or blasts wear down their `m_Health`.

use crate::audio::PostEvent;
use crate::bindings::{hint, Act, Bindings};
use crate::gadgets::Explosion;
use crate::gameplay::{HitKind, Noise, NoiseKind, NpcStagger, Strikeable, Struck};
use crate::interact::InteractFocus;
use crate::level::{GameAssets, InstanceCollider, LevelInfo, LevelInstance, GROUP_LOOSE, GROUP_NPC, GROUP_PLAYER, GROUP_PROP, GROUP_SHOT, GROUP_SIGHT};
use crate::npc::Npc;
use crate::particles::SpawnEffect;
use crate::player::{Player, PlayerCamera};
use crate::GameState;
use bevy::prelude::*;
use bevy_rapier3d::prelude::*;
use dhcook::format::{Impact, Movable};
use std::collections::HashMap;

pub struct PropsPlugin;

impl Plugin for PropsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Held>()
            .init_resource::<PropRestore>()
            .init_resource::<TankBlasts>()
            .init_resource::<PropsTaken>()
            .init_resource::<PropKnocks>()
            .init_resource::<PropPhysicsStep>()
            .init_resource::<TankEvents>()
            .add_message::<PropGust>()
            .add_message::<PullProp>()
            .add_systems(PostUpdate, scale_prop_physics.before(PhysicsSet::SyncBackend).run_if(in_state(GameState::InGame)))
            .add_systems(PostUpdate, unscale_prop_physics.after(PhysicsSet::Writeback).run_if(in_state(GameState::InGame)))
            .add_systems(OnEnter(GameState::InGame), ((|mut h: ResMut<Held>| *h = Held::default()), setup_props.after(crate::level::LevelSpawnSet)))
            .add_systems(Update, held_hides_nothing.run_if(in_state(GameState::InGame)))
            .add_systems(Update, prop_focus.after(crate::interact::FocusSet).before(crate::interact::use_focus).run_if(in_state(GameState::InGame)))
            .add_systems(Update, (restore_props, restore_prop_states, restore_held_prop, pulled_props, hold_prop, make_tanks, prop_impacts, prop_hits, prop_step_meshes, tank_misses, sync_props, burst_tanks, prop_events, script_physics, prop_gusts, wake_props).chain().after(crate::player::PlayerMoveSet).run_if(in_state(GameState::InGame)));
    }
}

/// A Wind Blast's push on the loose props in its cone: from the eye along the aim, how far
/// and how wide, its force and extra lift (uu).
#[derive(Message, Clone, Copy)]
pub struct PropGust {
    pub eye: Vec3,
    pub dir: Vec3,
    pub reach: f32,
    pub half_angle: f32,
    pub force: f32,
    pub up: f32,
}

/// The original's Wind Blast gathers every actor in its cone, props too (roshan's r614/blink
/// research): each loose prop is pushed as a body would be, `m_Force` along the aim raised by
/// `m_ExtraUpForce` near it, times its factor; the heavy ones less.
fn prop_gusts(mut gusts: MessageReader<PropGust>, mut commands: Commands, props: Query<&Prop>, mut bodies: Query<(&GlobalTransform, &mut Velocity, Option<&ReadMassProperties>)>) {
    for g in gusts.read() {
        let flat = g.dir.with_y(0.0).normalize_or_zero();
        let cos_half = g.half_angle.cos();
        for prop in &props {
            let (Some(body), _) = prop.body() else { continue };
            if prop.hung || prop.is_live() {
                continue;
            }
            let Ok((gt, mut v, mass)) = bodies.get_mut(body) else { continue };
            let to = gt.translation() - g.eye;
            let d = to.length();
            let along = flat.dot(to.with_y(0.0).normalize_or_zero());
            if d >= g.reach || along <= cos_half {
                continue;
            }
            let near = 1.0 - (d / g.reach).min(1.0);
            let mut k = near * near;
            if d > 1.0 {
                let a = (along - cos_half) / (1.0 - cos_half);
                k *= a * a;
            }
            if k <= 0.0 {
                continue;
            }
            let z = g.dir.y * g.force;
            let z = if z < 0.0 { z + near * g.up } else { z.max(near * g.up) };
            let heavy = mass.map(|m| (m.get().mass / 40.0).max(1.0)).unwrap_or(1.0);
            v.linear += Vec3::new(g.dir.x * g.force, z, g.dir.z * g.force) * k * 0.5 * 0.01 / heavy;
            commands.entity(body).try_insert((RigidBody::Dynamic, Sleeping { sleeping: false, ..default() }));
        }
    }
}

/// Where a factory's tanks wait, unmade.
const PARK: Vec3 = Vec3::new(0.0, -2000.0, 0.0);
/// A factory's tank not shot down this long after it was made is missed (it has fallen past).
const TANK_LIFE: f32 = 6.0;

/// The factories' tanks (Oil Drop) burst (their pool, where) and missed, for the challenge.
#[derive(Resource, Default)]
pub struct TankEvents {
    pub burst: Vec<(u32, Vec3)>,
    pub missed: u32,
}

/// Kilograms by `m_WeightClass` (tiny, small, medium, large).
const MASS: [f32; 4] = [0.4, 2.0, 8.0, 25.0];
/// A factory's whale oil tank's mass for a push (see `script_physics`).
const TANK_MASS: f32 = 5.0;
/// The groups a loose prop collides with.
const LOOSE: Group = GROUP_LOOSE.union(GROUP_PROP).union(GROUP_NPC).union(GROUP_PLAYER).union(crate::ragdoll::GROUP_RAGDOLL);

#[derive(Resource, Default)]
struct PropPhysicsStep(Vec<(Entity, f32, Velocity, f32, Option<Damping>)>);

// Keep ECS/save velocities in world-time units. Only Rapier's step sees the scaled
// values; fixed bodies make stopped props resist impulses as well as gravity.
fn scale_prop_physics(
    tc: Res<crate::gameplay::TimeControl>, held: Res<Held>,
    props: Query<(Entity, &Prop)>,
    mut bodies: Query<(&mut RigidBody, &mut Velocity, &mut GravityScale, Option<&mut Damping>)>,
    mut step: ResMut<PropPhysicsStep>,
) {
    step.0.clear();
    let scale = tc.world_scale().clamp(0.0, 1.0);
    if scale == 1.0 { return; }
    for (entity, prop) in &props {
        if held.0 == Some(entity) { continue; }
        let Some(body) = prop.body else { continue };
        let Ok((mut mode, mut velocity, mut gravity, damping)) = bodies.get_mut(body) else { continue };
        if *mode != RigidBody::Dynamic { continue; }
        step.0.push((body, scale, *velocity, gravity.0, damping.as_deref().copied()));
        if let Some(mut damping) = damping {
            damping.linear_damping *= scale;
            damping.angular_damping *= scale;
        }
        if scale == 0.0 { *mode = RigidBody::Fixed; }
        velocity.linear *= scale;
        velocity.angular *= scale;
        gravity.0 *= scale * scale;
    }
}

fn unscale_prop_physics(
    mut step: ResMut<PropPhysicsStep>,
    mut bodies: Query<(&mut RigidBody, &mut Velocity, &mut GravityScale, Option<&mut Damping>)>,
) {
    for (body, scale, saved, gravity, damping) in step.0.drain(..) {
        let Ok((mut mode, mut velocity, mut g, current_damping)) = bodies.get_mut(body) else { continue };
        if let (Some(saved), Some(mut current)) = (damping, current_damping) { *current = saved; }
        if scale == 0.0 {
            *mode = RigidBody::Dynamic;
            *velocity = saved;
        } else {
            velocity.linear /= scale;
            velocity.angular /= scale;
        }
        g.0 = gravity;
    }
}

/// A prop on its level instance: its tweak (`scene.movables`), body and wear.
#[derive(Component)]
pub struct Prop {
    pub index: usize,
    health: f32,
    /// the instance's collider entity (a loose prop's physics body)
    body: Option<Entity>,
    last_vel: Vec3,
    /// thrown, not yet landed
    thrown: bool,
    /// impacts sound at most this often
    quiet: f32,
    /// held off Corvo for a moment after leaving his hands
    released: f32,
    /// the body sits at its box's centre, this far (rotated) from the instance's origin
    offset: Vec3,
    /// still settling where the level put it
    settling: bool,
    /// hanging by joints (`Movable::joints`) the scripts haven't destroyed
    hung: bool,
    /// a factory's tank (`Movable::pool`): seconds since it was made, while out
    live: Option<f32>,
    /// how many of its steps it has taken (`Movable::steps`: the last is its break)
    steps: usize,
    /// still at rest where the level put it, held still (`wake_props`)
    dormant: bool,
}

impl Prop {
    /// A factory's tank out (made, not yet burst or missed).
    pub fn is_live(&self) -> bool {
        self.live.is_some()
    }

    /// Its physics body and where that sits from the prop's origin.
    pub fn body(&self) -> (Option<Entity>, Vec3) {
        (self.body, self.offset)
    }
}

/// Props bursting (a whale oil tank's `m_pExplosion`): where, and the blast; and the props
/// broken (their instances, for the level scripts).
#[derive(Resource, Default)]
pub struct TankBlasts(pub Vec<(Vec3, dhcook::format::TrapBlast)>, pub Vec<u32>, pub Vec<(u32, usize)>);

/// Props Corvo picked up (their instances), for the level scripts.
#[derive(Resource, Default)]
pub struct PropsTaken(pub Vec<u32>);

/// The level scripts hear of props picked up (`DisSeqEvent_MovablePickedUp`) and broken
/// (`DisSeqEvent_BreakableBroken`).
/// Props knocked about (their instances, how hard), for the scripts' `SeqEvent_RigidBodyCollision`.
#[derive(Resource, Default)]
pub struct PropKnocks(pub Vec<(u32, f32)>);

/// `SeqAct_SetPhysics` on props: falling (`PHYS_RigidBody`), held still (`PHYS_None`), or
/// moved by a matinee (`PHYS_Interpolating`).
#[allow(clippy::type_complexity)]
fn script_physics(
    mut commands: Commands,
    vm: Option<ResMut<crate::kismet::Vm>>,
    level: Option<Res<LevelInfo>>,
    mut props: Query<&mut Prop>,
    mut bodies: Query<(&Transform, &mut Velocity), Without<Prop>>,
    (time, mut lines): (Res<Time>, Local<Vec<(f32, Vec3, [f32; 7])>>),
) {
    let (Some(mut vm), Some(level)) = (vm, level) else { return };
    let g = vm.g.clone();
    // the scripts' pushes along a line (`RB_LineImpulseActor`): what lies on it within its reach
    // is thrown along it, the nearest alone where it stops at the first; kept a moment for what the
    // scripts put there that frame (the Oil Rain trial's tank, made at the wagon's door as the
    // push goes off)
    lines.extend(std::mem::take(&mut vm.line_impulses).into_iter().map(|(at, li)| (0.3, at, li)));
    let dt = time.delta_secs();
    lines.retain_mut(|(left, at, [dx, dy, dz, range, strength, vel_change, first])| {
        *left -= dt;
        let dir = Vec3::new(*dx, *dy, *dz).normalize_or(Vec3::X);
        let mut hits: Vec<(f32, Entity, f32)> = Vec::new();
        for p in &props {
            let Some(m) = level.scene.movables.get(p.index).filter(|m| !m.fixed) else { continue };
            let Some(b) = p.body else { continue };
            let Ok((bt, _)) = bodies.get(b) else { continue };
            let to = bt.translation - *at;
            let t = to.dot(dir);
            // (within its reach, and as near the line as a thing's half breadth)
            if t < -0.3 || t > *range + 0.3 || (to - dir * t).length() > 0.6 {
                continue;
            }
            // (a factory's tank its weight's mass, else our reading: the Oil Rain trial's, thrown
            // from the wagons 23 m out and 18 m down to the platform Corvo starts on, 10.6 m/s)
            hits.push((t, b, if m.tank.is_some() { TANK_MASS } else { MASS[m.weight.min(3) as usize] }));
        }
        if hits.is_empty() {
            return *left > 0.0;
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let n = if *first > 0.0 { 1 } else { hits.len() };
        for &(_, b, mass) in hits.iter().take(n) {
            if let Ok((_, mut v)) = bodies.get_mut(b) {
                v.linear += dir * *strength * 0.01 / if *vel_change > 0.0 { 1.0 } else { mass };
            }
            commands.entity(b).try_insert((RigidBody::Dynamic, Sleeping { sleeping: false, ..default() }));
        }
        if std::env::var_os("DH_PROP_LOG").is_some() {
            info!("props: a push along a line from {at:.2} throws {n} thing(s)");
        }
        false
    });
    // the scripts' physics bursts (`RB_RadialImpulseActor`): the loose things in reach are
    // thrown outward (an impulse over their weight, or a speed outright), less at the edge
    for (at, [radius, strength, vel_change, linear]) in std::mem::take(&mut vm.impulses) {
        for p in &props {
            let Some(m) = level.scene.movables.get(p.index).filter(|m| !m.fixed) else { continue };
            let Some(b) = p.body else { continue };
            let Ok((bt, mut v)) = bodies.get_mut(b) else { continue };
            let to = bt.translation - at;
            let d = to.length();
            if d > radius {
                continue;
            }
            let fade = if linear > 0.0 { 1.0 - d / radius.max(0.01) } else { 1.0 };
            let dv = strength * 0.01 * fade / if vel_change > 0.0 { 1.0 } else { MASS[m.weight.min(3) as usize] };
            v.linear += to.normalize_or(Vec3::Y) * dv;
            commands.entity(b).try_insert((RigidBody::Dynamic, Sleeping { sleeping: false, ..default() }));
        }
    }
    // the joints the scripts destroyed: what hung by them falls
    if !vm.joints_broken.is_empty() {
        for mut p in &mut props {
            let Some(m) = level.scene.movables.get(p.index) else { continue };
            if !p.hung || !m.joints.iter().all(|j| vm.joints_broken.contains(j)) {
                continue;
            }
            p.hung = false;
            p.settling = false;
            if let Some(b) = p.body {
                commands.entity(b).try_insert((RigidBody::Dynamic, Sleeping { sleeping: false, ..default() }));
            }
        }
    }
    // velocities the scripts give things (`SeqAct_SetVelocity`)
    for (a, vel) in std::mem::take(&mut vm.velocities) {
        let Some(ka) = g.actors.get(a as usize) else { continue };
        for p in &props {
            let Some(m) = level.scene.movables.get(p.index) else { continue };
            if ka.instances.contains(&m.instance) && !m.fixed {
                if let Some(b) = p.body {
                    commands.entity(b).try_insert((RigidBody::Dynamic, Velocity { linear: vel, angular: Vec3::ZERO }, Sleeping { sleeping: false, ..default() }));
                }
            }
        }
    }
    if vm.set_physics.is_empty() {
        return;
    }
    for (targets, mode) in std::mem::take(&mut vm.set_physics) {
        let insts: Vec<u32> = targets.iter().filter_map(|v| if let crate::kismet::Val::Actor(a) = v { g.actors.get(*a as usize) } else { None }).flat_map(|a| a.instances.iter().copied()).collect();
        for mut p in &mut props {
            let Some(m) = level.scene.movables.get(p.index) else { continue };
            if !insts.contains(&m.instance) || m.fixed {
                continue;
            }
            let Some(b) = p.body else { continue };
            // (the scripts' say from now on)
            p.dormant = false;
            match mode.as_str() {
                "PHYS_RigidBody" => {
                    commands.entity(b).try_insert((RigidBody::Dynamic, Sleeping { sleeping: false, ..default() }));
                }
                "PHYS_Interpolating" => {
                    commands.entity(b).try_insert(RigidBody::KinematicPositionBased);
                }
                _ => {
                    commands.entity(b).try_insert(RigidBody::Fixed);
                }
            }
        }
    }
}

fn prop_events(mut taken: ResMut<PropsTaken>, mut blasts: ResMut<TankBlasts>, mut knocks: ResMut<PropKnocks>, mut used: MessageWriter<crate::interact::Interaction>) {
    for (instance, speed) in knocks.0.drain(..) {
        used.write(crate::interact::Interaction::Knocked { instance, speed });
    }
    for instance in taken.0.drain(..) {
        used.write(crate::interact::Interaction::Movable { instance, broken: false });
    }
    for instance in blasts.1.drain(..) {
        used.write(crate::interact::Interaction::Movable { instance, broken: true });
    }
    for (instance, out) in blasts.2.drain(..) {
        used.write(crate::interact::Interaction::BrokenStep { instance, out });
    }
}

fn burst_tanks(mut q: ResMut<TankBlasts>, settings: Res<crate::settings::Settings>, mut blasts: MessageWriter<crate::gadgets::Explosion>) {
    for (at, b) in q.0.drain(..) {
        let damage = b.damage[settings.difficulty.min(3) as usize];
        blasts.write(crate::gadgets::Explosion { at, radius: b.radius.max(1.0), full: b.full, damage, effect: "grenade", player: Some([b.player_radius, b.player_full]), kind: HitKind::Explosion, silent: false });
    }
}

/// The prop in Corvo's hands (its instance), and how long his hands stay busy after a throw.
#[derive(Resource, Default)]
pub struct Held(pub Option<Entity>, pub f32);

impl Held {
    /// no sword while the hands are full (or just threw)
    pub fn busy(&self) -> bool {
        self.0.is_some() || self.1 > 0.0
    }
}

/// A loaded save's props to put back: (movable, `None` broken, else where it lies).
#[derive(Resource, Default)]
pub struct PropRestore(pub Option<Vec<(u32, Option<([f32; 3], [f32; 4])>)>>, pub Option<u32>, pub Vec<PropStateSave>);

#[derive(serde::Serialize, serde::Deserialize)]
pub struct PropStateSave {
    index: usize,
    health: f32,
    last_velocity: [f32; 3],
    thrown: bool,
    quiet: f32,
    released: f32,
    settling: bool,
    body: Option<([f32; 3], [f32; 3], f32, u8)>,
    #[serde(default)]
    dormant: bool,
}

impl Prop {
    pub fn save_state(&self, body: Option<(&Velocity, &GravityScale, &RigidBody)>) -> PropStateSave {
        PropStateSave {
            index: self.index, health: self.health, last_velocity: self.last_vel.to_array(),
            thrown: self.thrown, quiet: self.quiet, released: self.released, settling: self.settling,
            body: body.map(|(v, g, b)| (v.linear.to_array(), v.angular.to_array(), g.0, match b {
                RigidBody::Fixed => 0, RigidBody::Dynamic => 1,
                RigidBody::KinematicPositionBased => 2, RigidBody::KinematicVelocityBased => 3,
            })),
            dormant: self.dormant,
        }
    }
}

fn restore_prop_states(
    mut restore: ResMut<PropRestore>,
    mut props: Query<&mut Prop>,
    mut bodies: Query<(&mut Velocity, &mut GravityScale, &mut RigidBody, &mut CollisionGroups)>,
) {
    restore.2.retain(|saved| {
        let Some(mut prop) = props.iter_mut().find(|p| p.index == saved.index) else { return true };
        if let Some((linear, angular, gravity, kind)) = saved.body {
            let Some(body) = prop.body else { return true };
            let Ok((mut v, mut g, mut b, mut groups)) = bodies.get_mut(body) else { return true };
            v.linear = Vec3::from(linear);
            v.angular = Vec3::from(angular);
            g.0 = gravity;
            *b = match kind { 1 => RigidBody::Dynamic, 2 => RigidBody::KinematicPositionBased, 3 => RigidBody::KinematicVelocityBased, _ => RigidBody::Fixed };
            if saved.released > 0.0 { groups.filters = LOOSE.difference(GROUP_PLAYER); }
        }
        prop.health = saved.health;
        prop.last_vel = Vec3::from(saved.last_velocity);
        prop.thrown = saved.thrown;
        prop.quiet = saved.quiet;
        prop.released = saved.released;
        prop.settling = saved.settling;
        prop.dormant = saved.dormant;
        if saved.thrown && std::env::var("DH_PROP_LOG").is_ok() {
            info!("restored thrown prop {}: health {}, body {:?}", saved.index, saved.health, saved.body);
        }
        false
    });
}

fn restore_held_prop(
    mut commands: Commands,
    mut restore: ResMut<PropRestore>,
    mut held: ResMut<Held>,
    mut props: Query<(Entity, &mut Prop)>,
    mut bodies: Query<(&mut GravityScale, &mut CollisionGroups, &mut Velocity)>,
) {
    let Some(index) = restore.1 else { return };
    let Some((entity, mut prop)) = props.iter_mut().find(|(_, p)| p.index == index as usize) else { return };
    let Some(body) = prop.body else { return };
    let Ok((mut gravity, mut groups, mut velocity)) = bodies.get_mut(body) else { return };
    gravity.0 = 0.0;
    groups.filters = LOOSE.difference(GROUP_PLAYER);
    *velocity = Velocity::zero();
    commands.entity(body).insert(RigidBody::Dynamic);
    prop.thrown = false;
    prop.released = 0.0;
    held.0 = Some(entity);
    held.1 = 0.0;
    restore.1 = None;
}

#[cfg(test)]
mod held_save_tests {
    use super::*;

    #[test]
    fn stopped_prop_physics_preserves_momentum_and_resumes_motion() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::scene::ScenePlugin, TransformPlugin, RapierPhysicsPlugin::<NoUserData>::default()))
            .init_resource::<Assets<Mesh>>().init_resource::<Held>().init_resource::<PropPhysicsStep>()
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(std::time::Duration::from_millis(20)))
            .insert_resource(crate::gameplay::TimeControl { bend_remaining: 10.0, world_dilation: 0.0, ..default() })
            .add_systems(PostUpdate, scale_prop_physics.before(PhysicsSet::SyncBackend))
            .add_systems(PostUpdate, unscale_prop_physics.after(PhysicsSet::Writeback));
        let body = app.world_mut().spawn((Transform::from_xyz(0.0, 10.0, 0.0), RigidBody::Dynamic,
            Collider::ball(0.2), GravityScale(1.0), Velocity::linear(Vec3::X * 10.0))).id();
        let prop = app.world_mut().spawn(Prop { index: 0, health: 10.0, body: Some(body),
            last_vel: Vec3::X * 10.0, thrown: true, quiet: 0.0, released: 0.2, offset: Vec3::ZERO,
            settling: false, hung: false, live: None, steps: 0, dormant: false }).id();
        for _ in 0..4 { app.update(); }
        assert_eq!(app.world().get::<Transform>(body).unwrap().translation, Vec3::new(0.0, 10.0, 0.0));
        assert_eq!(app.world().get::<Velocity>(body).unwrap().linear, Vec3::X * 10.0);
        assert_eq!(*app.world().get::<RigidBody>(body).unwrap(), RigidBody::Dynamic);
        app.world_mut().resource_mut::<crate::gameplay::TimeControl>().world_dilation = 1.0;
        app.update();
        let moving = app.world().get::<Transform>(body).unwrap().translation;
        assert!(moving.x > 0.0 && moving.y < 10.0);
        app.world_mut().resource_mut::<crate::gameplay::TimeControl>().world_dilation = 0.5;
        app.update();
        let slowed = app.world().get::<Transform>(body).unwrap().translation;
        assert!(((slowed.x - moving.x) - moving.x * 0.5).abs() < 1e-5);
        assert!((app.world().get::<Velocity>(body).unwrap().linear.x - 10.0).abs() < 1e-5);
        app.world_mut().resource_mut::<crate::gameplay::TimeControl>().world_dilation = 0.0;
        app.world_mut().resource_mut::<Held>().0 = Some(prop);
        app.update();
        assert!(app.world().get::<Transform>(body).unwrap().translation.x > slowed.x);
        app.world_mut().resource_mut::<Held>().0 = None;
        app.world_mut().entity_mut(body).insert((GravityScale(0.0), Damping { linear_damping: 4.0, angular_damping: 8.0 }));
        let mut damped = Vec::new();
        for scale in [1.0, 0.5, 0.0] {
            app.world_mut().resource_mut::<crate::gameplay::TimeControl>().world_dilation = scale;
            app.world_mut().entity_mut(body).insert(Velocity { linear: Vec3::X * 10.0, angular: Vec3::Y * 10.0 });
            app.update();
            let v = app.world().get::<Velocity>(body).unwrap();
            damped.push((v.linear.x, v.angular.y));
            let d = app.world().get::<Damping>(body).unwrap();
            assert_eq!((d.linear_damping, d.angular_damping), (4.0, 8.0));
        }
        assert!(damped[0].0 < damped[1].0 && damped[1].0 < 10.0);
        assert!(damped[0].1 < damped[1].1 && damped[1].1 < 10.0);
        assert_eq!(damped[2], (10.0, 10.0));
    }

    #[test]
    fn damaged_thrown_prop_round_trip_restores_momentum_and_release_state() {
        let mut app = App::new();
        app.init_resource::<PropRestore>().add_systems(Update, restore_prop_states);
        let mut prop = Prop { index: 8, health: 3.0, body: None, last_vel: Vec3::X * 12.0,
            thrown: true, quiet: 0.4, released: 0.2, offset: Vec3::ZERO, settling: false, hung: false, live: None, steps: 0, dormant: false };
        let velocity = Velocity { linear: Vec3::new(10.0, 2.0, 0.0), angular: Vec3::Y * 3.0 };
        let saved = prop.save_state(Some((&velocity, &GravityScale(1.0), &RigidBody::Dynamic)));
        let saved = serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
        app.world_mut().resource_mut::<PropRestore>().2.push(saved);
        app.update(); // a streamed body's creation may be delayed
        assert_eq!(app.world().resource::<PropRestore>().2.len(), 1);
        let body = app.world_mut().spawn((Velocity::zero(), GravityScale(0.0), RigidBody::Fixed, CollisionGroups::new(GROUP_PROP, LOOSE))).id();
        prop.body = Some(body);
        prop.health = 100.0;
        prop.thrown = false;
        prop.last_vel = Vec3::ZERO;
        prop.released = 0.0;
        let entity = app.world_mut().spawn(prop).id();
        app.update();
        let restored = app.world().get::<Prop>(entity).unwrap();
        assert_eq!(restored.health, 3.0);
        assert!(restored.thrown);
        assert_eq!(restored.last_vel, Vec3::X * 12.0);
        assert_eq!(restored.released, 0.2);
        assert_eq!(app.world().get::<Velocity>(body).unwrap().linear, velocity.linear);
        assert_eq!(app.world().get::<Velocity>(body).unwrap().angular, velocity.angular);
        assert_eq!(app.world().get::<GravityScale>(body).unwrap().0, 1.0);
        assert_eq!(*app.world().get::<RigidBody>(body).unwrap(), RigidBody::Dynamic);
        assert!(!app.world().get::<CollisionGroups>(body).unwrap().filters.intersects(GROUP_PLAYER));
        assert!(app.world().resource::<PropRestore>().2.is_empty());
        app.world_mut().get_mut::<Velocity>(body).unwrap().linear = Vec3::ZERO;
        app.update();
        assert_eq!(app.world().get::<Velocity>(body).unwrap().linear, Vec3::ZERO);
    }

    #[test]
    fn saved_hold_waits_for_the_body_and_restores_carry_physics() {
        let mut app = App::new();
        app.insert_resource(PropRestore(None, Some(7), Vec::new())).init_resource::<Held>()
            .add_systems(Update, restore_held_prop);
        app.update();
        assert_eq!(app.world().resource::<PropRestore>().1, Some(7));
        let body = app.world_mut().spawn((GravityScale(1.0), CollisionGroups::new(GROUP_PROP, LOOSE), Velocity::linear(Vec3::X), RigidBody::Fixed)).id();
        let prop = app.world_mut().spawn(Prop {
            index: 7, health: 10.0, body: Some(body), last_vel: Vec3::ZERO,
            thrown: true, quiet: 0.0, released: 0.5, offset: Vec3::ZERO, settling: false, hung: false, live: None, steps: 0, dormant: false,
        }).id();
        app.update();
        assert_eq!(app.world().resource::<Held>().0, Some(prop));
        assert!(app.world().resource::<PropRestore>().1.is_none());
        assert_eq!(app.world().get::<GravityScale>(body).unwrap().0, 0.0);
        assert_eq!(*app.world().get::<RigidBody>(body).unwrap(), RigidBody::Dynamic);
        assert_eq!(app.world().get::<Velocity>(body).unwrap().linear, Vec3::ZERO);
        assert!(!app.world().get::<CollisionGroups>(body).unwrap().filters.intersects(GROUP_PLAYER));
        assert!(!app.world().get::<Prop>(prop).unwrap().thrown);
        // Restoration is one-shot: a later drop must not be undone.
        app.world_mut().resource_mut::<Held>().0 = None;
        app.update();
        assert!(app.world().resource::<Held>().0.is_none());
    }
}

/// The props as a save left them: the broken ones gone (quietly), the loose ones where they lay.
fn restore_props(mut commands: Commands, mut restore: ResMut<PropRestore>, props: Query<(Entity, &Prop)>, mut tf: Query<&mut Transform>) {
    let Some(list) = restore.0.take() else { return };
    let saved: HashMap<u32, Option<([f32; 3], [f32; 4])>> = list.into_iter().collect();
    for (e, p) in &props {
        match saved.get(&(p.index as u32)) {
            Some(None) => {
                commands.entity(e).despawn();
                if let Some(b) = p.body {
                    commands.entity(b).despawn();
                }
            }
            Some(Some((at, rot))) => {
                let (at, rot) = (Vec3::from(*at), Quat::from_array(*rot));
                if let Ok(mut t) = tf.get_mut(e) {
                    t.translation = at;
                    t.rotation = rot;
                }
                if let Some(Ok(mut bt)) = p.body.map(|b| tf.get_mut(b)) {
                    bt.translation = at + rot * p.offset;
                    bt.rotation = rot;
                }
            }
            None => {}
        }
    }
}

/// Props still where the level put them wake as something moving touches them (a thrown
/// thing, a falling body, a woken prop, a piece of something broken), as PhysX wakes a
/// sleeping body; a blast, a blow, a gust, a hand or the scripts wake them on their own.
fn wake_props(mut commands: Commands, rapier: ReadRapierContext, mut props: Query<&mut Prop>, bodies: Query<(&RigidBody, Option<&Velocity>)>) {
    let Ok(ctx) = rapier.single() else { return };
    for mut p in &mut props {
        if !p.dormant {
            continue;
        }
        let Some(b) = p.body else { continue };
        // (moved by something else already)
        if bodies.get(b).is_ok_and(|(rb, _)| *rb != RigidBody::Fixed) {
            p.dormant = false;
            continue;
        }
        let moving = |e: Option<Entity>| e.filter(|e| *e != b).and_then(|e| bodies.get(e).ok()).is_some_and(|(rb, v)| *rb == RigidBody::Dynamic && v.is_some_and(|v| v.linear.length() > 0.1 || v.angular.length() > 0.5));
        let touched = ctx.contact_pairs_with(b).any(|pair| pair.has_any_active_contact() && pair.manifolds().any(|m| m.num_points() > 0 && (moving(m.rigid_body1()) || moving(m.rigid_body2()))));
        if touched {
            p.dormant = false;
            commands.entity(b).try_insert((RigidBody::Dynamic, Sleeping { sleeping: false, ..default() }));
        }
    }
}

/// A prop in Corvo's hands keeps him from no one's sight, as one let go of does again.
fn held_hides_nothing(held: Res<Held>, mut last: Local<Option<(Entity, Group)>>, props: Query<&Prop>, mut bodies: Query<&mut CollisionGroups>) {
    let body = held.0.and_then(|e| props.get(e).ok()).and_then(|p| p.body);
    if last.map(|l| l.0) == body {
        return;
    }
    if let Some((Ok(mut g), hid)) = last.take().map(|(b, hid)| (bodies.get_mut(b), hid)) {
        g.memberships |= hid;
    }
    if let Some((b, Ok(mut g))) = body.map(|b| (b, bodies.get_mut(b))) {
        let hid = g.memberships & GROUP_SIGHT;
        g.memberships &= !GROUP_SIGHT;
        *last = Some((b, hid));
    }
}

/// A broken prop's piece, gone after a while.
#[derive(Component)]
struct Chunk(f32);

fn setup_props(
    mut commands: Commands,
    level: Option<Res<LevelInfo>>,
    instances: Query<(Entity, &LevelInstance, &Transform, Option<&InstanceCollider>)>,
) {
    let Some(level) = level else { return };
    let scene = &level.scene;
    let by_index: HashMap<u32, (Entity, Transform, Option<Entity>)> = instances.iter().map(|(e, li, t, c)| (li.index, (e, *t, c.map(|c| c.0)))).collect();
    let (mut loose, mut fixed) = (0, 0);
    for (i, m) in scene.movables.iter().enumerate() {
        let Some(&(e, t, col)) = by_index.get(&m.instance) else { continue };
        // (settling at the start makes no sound)
        let mut prop = Prop { index: i, health: m.health.max(1.0), body: None, last_vel: Vec3::ZERO, thrown: false, quiet: 1.0, released: 0.0, offset: Vec3::ZERO, settling: true, hung: !m.joints.is_empty(), live: None, steps: 0, dormant: false };
        if m.fixed {
            // a breakable in the way: weapons wear it down (its collider goes with it)
            // (the scripts may remove it as the level starts: `try_`)
            if let Some(c) = col {
                commands.entity(c).try_insert(Strikeable(e));
            }
            prop.body = col;
            fixed += 1;
        } else if let Some(inst) = scene.instances.get(m.instance as usize) {
            // loose: a box of its bounds, of its weight
            let Some(mesh) = scene.meshes.get(inst.mesh as usize) else { continue };
            let (min, max) = (Vec3::from(mesh.min) * t.scale, Vec3::from(mesh.max) * t.scale);
            let half = ((max - min) * 0.5).max(Vec3::splat(0.02));
            // a plain box about the body's origin (a compound one trips the character
            // controllers' pushing), the body at its centre
            let shape = Collider::cuboid(half.x, half.y, half.z);
            prop.offset = (min + max) * 0.5;
            // (a factory's tank waits out of the way)
            let at = if m.pool.is_some() { Transform::from_translation(PARK) } else { Transform::from_translation(t.translation + t.rotation * prop.offset).with_rotation(t.rotation) };
            let body = col.unwrap_or_else(|| commands.spawn(DespawnOnExit(GameState::InGame)).id());
            // the light ones stop no one (a thrown one striking someone is caught by
            // `prop_impacts`)
            let with = if m.weight <= 1 { LOOSE.difference(GROUP_PLAYER).difference(GROUP_NPC) } else { LOOSE };
            // (at rest where the level put it until something disturbs it, as UE3's rigid bodies
            // start asleep: `bWakeOnLevelStart` off. Simulated from the start, those not quite
            // on their shelves and tables fell as the level began, some a metre to the floor,
            // and the guards nearby went to look at the noise)
            prop.dormant = m.tank.is_none() && !prop.hung && m.pool.is_none();
            commands
                .entity(body)
                .try_remove::<(crate::footsteps::ColliderSurfaces, crate::level::Stops)>()
                .try_insert((
                    at,
                    // (a whale oil tank stays seated in its receptacle until taken, a PA speaker
                    // hangs by its joint)
                    if m.tank.is_some() || prop.hung || prop.dormant { RigidBody::Fixed } else { RigidBody::Dynamic },
                    shape,
                    ColliderMassProperties::Mass(MASS[m.weight.min(3) as usize]),
                    CollisionGroups::new(if inst.blocks & dhcook::format::BLOCK_SIGHT != 0 { GROUP_PROP | GROUP_SIGHT } else { GROUP_PROP }, with),
                    Velocity::zero(),
                    Damping { linear_damping: 0.1, angular_damping: 0.4 },
                    Ccd::enabled(),
                    // at rest where it was put, until something disturbs it
                    Sleeping { sleeping: true, ..default() },
                    GravityScale(1.0),
                    Strikeable(e),
                ));
            prop.body = Some(body);
            loose += 1;
        }
        commands.entity(e).try_insert(prop);
    }
    if loose + fixed > 0 {
        info!("{loose} loose props, {fixed} breakables");
    }
}

/// Looking at a light prop: [Use] picks it up; held: [Use] drops it, [Attack] throws it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prop_focus(
    mut commands: Commands,
    mut taken: ResMut<PropsTaken>,
    bind: Res<Bindings>,
    level: Option<Res<LevelInfo>>,
    rapier: ReadRapierContext,
    mut focus: ResMut<InteractFocus>,
    mut held: ResMut<Held>,
    mut props: Query<&mut Prop>,
    grenades: Query<(), With<crate::gadgets::Grenade>>,
    strikeables: Query<&Strikeable>,
    mut bodies: Query<(&mut Velocity, &mut GravityScale, &mut CollisionGroups)>,
    player: Query<(Entity, &Player)>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    (carry, possession, peek, stats): (Res<crate::carry::Carry>, Res<crate::possession::Possession>, Res<crate::keyhole::Peek>, Res<crate::gameplay::PlayerStats>),
    (mut sfx, attrs, paused, doors, usables): (MessageWriter<PostEvent>, Res<crate::gamedata::Attrs>, Res<crate::hud::Paused>, Query<(), With<crate::interact::Door>>, Query<&crate::interact::Usable>),
) {
    if paused.0 { return; }
    let Some(level) = level else { return };
    let (Ok((pe, p)), Ok(c)) = (player.single(), cam.single()) else { return };
    // Live grenades share the carrying context, but their fuse and release are
    // handled by `gadgets`. Do not clear that hold or take a prop behind one.
    if held.0.or(focus.1).is_some_and(|e| grenades.contains(e)) {
        return;
    }
    // in hand
    if let Some(e) = held.0 {
        let Ok(mut prop) = props.get_mut(e) else {
            held.0 = None;
            return;
        };
        // (a door, a lever, a socket under the crosshair is used with it in hand,
        // `m_bUsableWhileCarryingSomething`; before, Use let go of it whatever he looked at)
        let using = focus.0
            && match focus.1 {
                Some(e) => doors.contains(e) || usables.get(e).is_ok_and(|u| !u.hands_free),
                None => !focus.2.is_empty(),
            };
        // (drop, throw: the context line's, `prompts`)
        focus.0 = true;
        if !using {
            focus.1 = None;
            focus.2.clear();
            focus.3.clear();
        }
        let throw = bind.just_pressed(Act::Primary);
        // (damage taken drops it too: the original's hurt handler, as roshan's r614/blink
        // research decoded it)
        let hurt = stats.damage_flash > 0.9;
        if bind.just_pressed(Act::Use) && !using || throw || hurt || stats.dead || possession.host.is_some() {
            held.0 = None;
            held.1 = 0.3;
            prop.released = 0.35;
            if let Some(Ok((mut v, mut g, _))) = prop.body.map(|b| bodies.get_mut(b)) {
                g.0 = 1.0;
                if throw {
                    let m = &level.scene.movables[prop.index];
                    // (all at `ThrowStrength`, 2000 uu/s, whatever they weigh: roshan's r614/blink
                    // research)
                    v.linear = c.forward().as_vec3() * attrs.throw.max(5.0);
                    v.angular = Vec3::new(rand::random::<f32>() - 0.5, rand::random::<f32>() - 0.5, rand::random::<f32>() - 0.5) * 6.0;
                    if std::env::var("DH_PROP_LOG").is_ok() {
                        info!("throw {} at {:.1} m/s (strength {:.1}, weight {})", m.name, v.linear.length(), attrs.throw, m.weight);
                    }
                    prop.thrown = true;
                    // (a wall right ahead is struck at this speed)
                    prop.last_vel = v.linear;
                } else {
                    // (a drop gives it no speed of its own)
                    v.linear = Vec3::ZERO;
                    v.angular = Vec3::ZERO;
                }
            }
        }
        return;
    }
    // (not again straight after letting one go)
    if carry.carrying() || possession.host.is_some() || peek.at.is_some() || p.locked || held.1 > 0.0 {
        return;
    }
    // what Corvo looks at, within reach
    let Ok(ctx) = rapier.single() else { return };
    let filter = QueryFilter::default().exclude_collider(pe).groups(CollisionGroups::new(Group::ALL, GROUP_SHOT | GROUP_PROP | GROUP_NPC));
    let Some((hit, toi)) = ctx.cast_ray(c.translation(), c.forward().as_vec3(), crate::interact::USE_REACH, true, filter) else { return };
    if std::env::var("DH_PROP_LOG").is_ok() && bind.just_pressed(Act::Use) {
        info!("prop focus: ray hits {hit} at {toi:.2} (strikeable {:?})", strikeables.get(hit).ok().map(|s| s.0));
    }
    let Some(e) = strikeables.get(hit).ok().map(|s| s.0) else { return };
    let Ok(prop) = props.get(e) else { return };
    let m = &level.scene.movables[prop.index];
    if !m.interactable || m.fixed || prop.body.is_none() {
        return;
    }
    // nearer than whatever else is focused
    if focus.0 && focus.1.is_some() && toi > 1.2 {
        return;
    }
    let name = if m.name.is_empty() { "Object".to_string() } else { m.name.clone() };
    focus.0 = true;
    focus.1 = None;
    // (its interactable tweak's `m_InteractText`, "`GBA_Use` Carry": a press, not the bodies'
    // hold)
    focus.2 = format!("{} Carry", hint(Act::Use));
    focus.3 = name.to_string();
    if bind.just_pressed(Act::Use) {
        held.0 = Some(e);
        taken.0.push(m.instance);
        if let Some(b) = prop.body {
            commands.entity(b).try_insert(RigidBody::Dynamic);
        }
        if !m.grab_sound.is_empty() {
            sfx.write(PostEvent::named(&m.grab_sound, None));
        }
        if let Some(Ok((_, mut g, _))) = prop.body.map(|b| bodies.get_mut(b)) {
            g.0 = 0.0;
        }
    }
}

/// A prop drawn to Daud's hands by Pull (The Brigmore Witches): taken up from where it lies as
/// if grabbed, the hold drawing it in.
#[derive(Message, Clone, Copy)]
pub struct PullProp(pub Entity);

fn pulled_props(
    mut commands: Commands,
    mut pulls: MessageReader<PullProp>,
    mut held: ResMut<Held>,
    mut props: Query<&mut Prop>,
    mut bodies: Query<&mut GravityScale>,
    level: Option<Res<LevelInfo>>,
    (mut taken, mut sfx): (ResMut<PropsTaken>, MessageWriter<PostEvent>),
) {
    let Some(level) = level else { return };
    for PullProp(e) in pulls.read() {
        if held.0.is_some() {
            continue;
        }
        let Ok(mut prop) = props.get_mut(*e) else { continue };
        let Some(m) = level.scene.movables.get(prop.index) else { continue };
        let Some(b) = prop.body else { continue };
        prop.dormant = false;
        prop.thrown = false;
        prop.released = 0.0;
        commands.entity(b).try_insert(RigidBody::Dynamic);
        if let Ok(mut g) = bodies.get_mut(b) {
            g.0 = 0.0;
        }
        held.0 = Some(*e);
        held.1 = 0.0;
        taken.0.push(m.instance);
        if !m.grab_sound.is_empty() {
            sfx.write(PostEvent::named(&m.grab_sound, None));
        }
    }
}

/// Whether a prop can be taken up (and so pulled): loose, its body free.
pub fn takeable(level: &LevelInfo, prop: &Prop) -> bool {
    level.scene.movables.get(prop.index).is_some_and(|m| m.interactable && !m.fixed) && prop.body.is_some() && !prop.hung
}

/// How far ahead the empty hands hold a prop (`Twk_EmptyHands.m_fMovableHoldDist`, -100 uu)
/// and how much of it shows by its weight (`m_fShowMovableHeight_Tiny/Small/Medium/Large`, 75 /
/// 90 / 90 / 90 uu, against the 70 the hands' formula adds), m.
const HOLD_DIST: f32 = -1.0;
const SHOW_HEIGHT: [f32; 4] = [0.75, 0.9, 0.9, 0.9];

/// The prop in hand floats before Corvo's eyes, kept off him: as roshan's r614/blink research
/// decoded the empty hands' tick, its origin `forward x (box.min.x + box.max.x - HoldDist)`
/// ahead of the eye and `up x (box.min.z + box.max.z + 70 - ShowHeight)` below it, turned as
/// the view is (its own X along the view).
fn hold_prop(
    mut held: ResMut<Held>,
    mut props: Query<&mut Prop>,
    mut bodies: Query<(&Transform, &mut Velocity, &mut CollisionGroups)>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    level: Option<Res<LevelInfo>>,
    time: Res<Time>,
    tc: Res<crate::gameplay::TimeControl>,
) {
    let dt = time.delta_secs();
    held.1 = (held.1 - dt).max(0.0);
    let Some(level) = level else { return };
    // after release: back to colliding with Corvo
    for mut prop in &mut props {
        if prop.released > 0.0 {
            prop.released -= dt * tc.world_scale();
            if prop.released <= 0.0 {
                if let Some(Ok((_, _, mut g))) = prop.body.map(|b| bodies.get_mut(b)) {
                    let m = &level.scene.movables[prop.index];
                    g.filters = if m.weight <= 1 { LOOSE.difference(GROUP_PLAYER).difference(GROUP_NPC) } else { LOOSE };
                }
            }
        }
    }
    let (Some(e), Ok(c)) = (held.0, cam.single()) else { return };
    let Ok(prop) = props.get(e) else { return };
    let Some(Ok((t, mut v, mut g))) = prop.body.map(|b| bodies.get_mut(b)) else { return };
    g.filters = LOOSE.difference(GROUP_PLAYER);
    // (its box about its origin: the body sits at the box's centre, `offset`; the box's
    // forward is the mesh's X, its up the mesh's Y, UE's Z)
    let m = &level.scene.movables[prop.index];
    let (fwd, up) = (c.forward().as_vec3(), c.up().as_vec3());
    let ahead = 2.0 * prop.offset.x - HOLD_DIST;
    let below = 2.0 * prop.offset.y + 0.7 - SHOW_HEIGHT[m.weight.min(3) as usize];
    let turn = c.rotation() * Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let target = c.translation() + fwd * ahead - up * below + turn * prop.offset;
    let to = target - t.translation;
    v.linear = (to * 14.0).clamp_length_max(12.0);
    let (axis, mut angle) = (turn * t.rotation.inverse()).normalize().to_axis_angle();
    if angle > std::f32::consts::PI {
        angle -= std::f32::consts::TAU;
    }
    v.angular = (axis * angle * 14.0).clamp_length_max(20.0);
}

/// A knock: its sound, effect and noise (the contact system's), and a hard one breaks it.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn prop_impacts(
    mut commands: Commands,
    time: Res<Time>,
    tc: Res<crate::gameplay::TimeControl>,
    level: Option<Res<LevelInfo>>,
    assets: Option<Res<GameAssets>>,
    waters: Option<Res<crate::swim::Waters>>,
    held: Res<Held>,
    mut props: Query<(Entity, &mut Prop, &Transform)>,
    mut bodies: Query<(&Transform, &mut Velocity), Without<Prop>>,
    npcs: Query<(Entity, &Transform), (With<Npc>, Without<Prop>)>,
    (mut sfx, mut noise, mut fx, mut stagger): (MessageWriter<PostEvent>, MessageWriter<Noise>, MessageWriter<SpawnEffect>, MessageWriter<NpcStagger>),
    mut tank_blasts: ResMut<TankBlasts>,
    (mut knocks, mut world_hits, mut npc_hits): (ResMut<PropKnocks>, MessageWriter<crate::worlddamage::WorldDamage>, MessageWriter<crate::gameplay::NpcHit>),
) {
    let (Some(level), Some(assets)) = (level, assets) else { return };
    let dt = time.delta_secs() * tc.world_scale();
    if dt <= 0.0 { return; }
    for (e, mut prop, it) in &mut props {
        prop.quiet = (prop.quiet - dt).max(0.0);
        if prop.quiet <= 0.0 {
            prop.settling = false;
        }
        let Some(Ok((bt, mut v))) = prop.body.map(|b| bodies.get_mut(b)) else { continue };
        let before = prop.last_vel;
        prop.last_vel = v.linear;
        if std::env::var_os("DH_PROP_WAKE").is_some() {
            if v.linear.length() > 0.5 && before.length() <= 0.5 {
                info!("prop {} wakes at {:.2} ({:.1} m/s) t {:.2}", level.scene.movables[prop.index].name, bt.translation, v.linear.length(), time.elapsed_secs());
            }
            if v.linear.length() < 0.05 && before.length() >= 0.05 {
                let placed = level.scene.instances.get(level.scene.movables[prop.index].instance as usize).map(|i| Mat4::from_cols_array(&i.transform).transform_point3(prop.offset));
                info!("prop {} rests at {:.2}, placed at {:.2?} t {:.2}", level.scene.movables[prop.index].name, bt.translation, placed, time.elapsed_secs());
            }
        }
        if prop.thrown && std::env::var("DH_PROP_LOG").is_ok() {
            info!("thrown {}: {:.1} -> {:.1} m/s", level.scene.movables[prop.index].name, before.length(), v.linear.length());
        }
        if held.0 == Some(e) {
            continue;
        }
        // a thrown one flying into someone
        let struck = prop.thrown && before.length() > 3.0 && npcs.iter().any(|(_, nt)| (nt.translation + Vec3::Y * 0.3 - bt.translation).length() < 0.75);
        // a sudden stop is a knock, at the speed it had (a throw speeds it up: no knock)
        let speed = before.length();
        if !struck && (speed < 1.5 || v.linear.length() > speed * 0.75 || (before - v.linear).length() < speed * 0.4) {
            continue;
        }
        if struck {
            // it glances off them
            v.linear = -before * 0.2 + Vec3::Y;
            prop.last_vel = v.linear;
        }
        let m = &level.scene.movables[prop.index];
        let at = bt.translation;
        // against whom
        let body_hit = npcs.iter().find(|(_, nt)| (nt.translation + Vec3::Y * 0.3 - at).length() < 1.0);
        let in_water = waters.as_ref().is_some_and(|w| w.at(at).is_some());
        let against = if body_hit.is_some() {
            "Body"
        } else if in_water {
            "Env_Water"
        } else {
            "Environment"
        };
        if prop.quiet <= 0.0 {
            prop.quiet = 0.15;
            if let Some(im) = impact(m, against) {
                if !im.sound.is_empty() && (!im.scale_with_speed || speed >= im.min_speed * 0.5) {
                    sfx.write(PostEvent::named(&im.sound, Some(at)));
                }
                if let Some(ps) = im.particle {
                    fx.write(SpawnEffect { system: Some(ps), ..SpawnEffect::at("", at) });
                }
                if im.noise > 0.0 {
                    if std::env::var_os("DH_HEAR_LOG").is_some() {
                        info!("hearing: {} knocks at {speed:.1} m/s against {against} at {at:.1}", m.name);
                    }
                    noise.write(Noise { corvo: prop.thrown, pos: at, radius: im.noise, kind: if im.threatening { NoiseKind::Threatening } else { NoiseKind::Anomaly } });
                }
            }
        }
        if !prop.settling {
            knocks.0.push((m.instance, speed));
        }
        // the blow of a knock (`DisDamageType_Impact`): on what a thrown thing struck (a PA
        // speaker's scripts count three), and on itself (a fallen speaker breaks)
        if speed > 3.0 {
            use crate::worlddamage::{Reach, WorldDamage};
            if prop.thrown {
                world_hits.write(WorldDamage::player(Reach::Near { at, radius: 0.5, full: 0.5 }, speed * 10.0, "DisDamageType_Impact"));
            } else if let Some(b) = prop.body {
                world_hits.write(WorldDamage { reach: Reach::Hit { collider: b, at }, damage: speed * 10.0, kind: "DisDamageType_Impact", by_player: false });
            }
        }
        // a thrown prop that strikes someone staggers and hurts them (`m_Damage`)
        if let (Some((ne, _)), true) = (body_hit, prop.thrown && speed > m.hurt_speed) {
            stagger.write(NpcStagger { npc: ne, secs: 0.6, parried: false });
            npc_hits.write(crate::gameplay::NpcHit { npc: ne, damage: m.damage, kind: crate::gameplay::HitKind::Impact, from: at });
            noise.write(Noise { corvo: true, pos: at, radius: 6.0, kind: NoiseKind::Threatening });
        }
        // (settling as the level starts breaks nothing)
        let breaking = if prop.thrown { m.break_speed } else if prop.quiet > 0.0 && prop.settling { f32::INFINITY } else { m.break_speed_drop };
        if std::env::var("DH_PROP_LOG").is_ok() {
            info!("prop {} knocks {against} at {speed:.1} m/s (breaks at {breaking:.1})", m.name);
        }
        prop.thrown = false;
        if m.breaks.is_some() && speed >= breaking {
            break_prop(&mut commands, &assets, m, e, it, prop.body, &mut sfx, &mut noise, &mut fx, &mut tank_blasts);
        }
    }
}

/// The contact system's entry for a prop against something (the world if nothing closer).
fn impact<'a>(m: &'a Movable, against: &str) -> Option<&'a Impact> {
    m.impacts.iter().find(|i| i.against == against).or_else(|| m.impacts.iter().find(|i| i.against == "Environment"))
}

/// Gone to pieces: its break's sound, noise and effect, its chunks flying.
#[allow(clippy::too_many_arguments)]
fn break_prop(
    commands: &mut Commands,
    assets: &GameAssets,
    m: &Movable,
    e: Entity,
    t: &Transform,
    body: Option<Entity>,
    sfx: &mut MessageWriter<PostEvent>,
    noise: &mut MessageWriter<Noise>,
    fx: &mut MessageWriter<SpawnEffect>,
    tank_blasts: &mut TankBlasts,
) {
    let Some(b) = &m.breaks else { return };
    let at = t.translation;
    if let Some(bl) = &b.blast {
        tank_blasts.0.push((at, bl.clone()));
    }
    tank_blasts.1.push(m.instance);
    if std::env::var("DH_PROP_LOG").is_ok() {
        info!("prop {} breaks at {at:.2} ({} pieces)", m.name, b.chunks.len());
    }
    break_pieces(commands, assets, b, t, sfx, noise, fx);
    commands.entity(e).despawn();
    if let Some(b) = body {
        commands.entity(b).despawn();
    }
}

/// A break's sound, AI noise, effect and pieces (a prop's, a door's), where it stood.
pub fn break_pieces(commands: &mut Commands, assets: &GameAssets, b: &dhcook::format::BreakStep, t: &Transform, sfx: &mut MessageWriter<PostEvent>, noise: &mut MessageWriter<Noise>, fx: &mut MessageWriter<SpawnEffect>) {
    let at = t.translation;
    if !b.sound.is_empty() {
        sfx.write(PostEvent::named(&b.sound, Some(at)));
    }
    if b.noise > 0.0 {
        noise.write(Noise { corvo: false, pos: at, radius: b.noise, kind: if b.threatening { NoiseKind::Threatening } else { NoiseKind::Anomaly } });
    }
    if let Some(ps) = b.particle {
        fx.write(SpawnEffect { system: Some(ps), ..SpawnEffect::at("", at + t.rotation * Vec3::from(b.particle_offset)) });
    }
    for (mesh, _) in &b.chunks {
        let Some(parts) = assets.prop_chunks.get(mesh) else { continue };
        let dir = Vec3::new(rand::random::<f32>() - 0.5, rand::random::<f32>() * 0.8, rand::random::<f32>() - 0.5).normalize_or(Vec3::Y);
        let mut ec = commands.spawn((
            Chunk(8.0),
            *t,
            Visibility::default(),
            RigidBody::Dynamic,
            Collider::ball(0.08 * t.scale.max_element().max(0.2)),
            CollisionGroups::new(GROUP_PROP, GROUP_LOOSE | GROUP_PROP),
            Velocity { linear: dir * 3.0, angular: dir.cross(Vec3::Y) * 8.0 },
            DespawnOnExit(GameState::InGame),
        ));
        ec.with_children(|c| {
            for (mh, mat) in &parts.parts {
                let mut p = c.spawn((Mesh3d(mh.clone()), bevy::mesh::MeshTag(0)));
                mat.apply(&mut p);
            }
        });
    }
}

/// Struck by a blade, a bolt or a bullet, or caught in a blast: worn down, broken, knocked.
#[allow(clippy::too_many_arguments)]
fn prop_hits(
    mut commands: Commands,
    mut struck: MessageReader<Struck>,
    mut blasts: MessageReader<Explosion>,
    level: Option<Res<LevelInfo>>,
    assets: Option<Res<GameAssets>>,
    mut props: Query<(Entity, &mut Prop, &Transform)>,
    mut bodies: Query<&mut Velocity>,
    (mut sfx, mut noise, mut fx): (MessageWriter<PostEvent>, MessageWriter<Noise>, MessageWriter<SpawnEffect>),
    mut tank_blasts: ResMut<TankBlasts>,
    mut vm: Option<ResMut<crate::kismet::Vm>>,
    mut tank_events: ResMut<TankEvents>,
    attrs: Res<crate::gamedata::Attrs>,
) {
    let (Some(level), Some(assets)) = (level, assets) else {
        struck.clear();
        blasts.clear();
        return;
    };
    // (each hit: what, how hard, from where, its kind)
    let mut hits: Vec<(Entity, f32, Vec3, HitKind)> = struck
        .read()
        .map(|s| {
            let dmg = match s.kind {
                HitKind::Explosion | HitKind::EnemyExplosion | HitKind::GrenadeThrowback | HitKind::StickyGrenade | HitKind::ExplosiveBullet | HitKind::Fire => 999.0,
                _ => s.damage,
            };
            (s.target, dmg, s.at, s.kind)
        })
        .collect();
    // the scripts' damage (`SeqAct_ModifyHealth`: a fallen PA speaker's), no knock with it
    let mut scripted: Vec<Entity> = Vec::new();
    if let Some(vm) = vm.as_mut() {
        for (insts, dmg) in std::mem::take(&mut vm.prop_damage) {
            for (e, p, t) in &props {
                if level.scene.movables.get(p.index).is_some_and(|m| insts.contains(&m.instance)) {
                    hits.push((e, dmg, t.translation, HitKind::ByOthers));
                    scripted.push(e);
                }
            }
        }
    }
    for b in blasts.read() {
        for (e, _, t) in &props {
            let d = t.translation.distance(b.at);
            if d < b.radius {
                hits.push((e, b.damage * (1.0 - d / b.radius).max(0.2), b.at, b.kind));
            }
        }
    }
    for (e, dmg, from, kind) in hits {
        let Ok((_, mut prop, t)) = props.get_mut(e) else { continue };
        let Some(m) = level.scene.movables.get(prop.index) else { continue };
        // a factory's tank in the air: the damage events the scripts bound to it
        // (`SeqAct_AttachToEvent` on the factory's "Spawned"): Oil Drop's gifts, its combos' cues
        if let (Some(vm), Some(name), true) = (vm.as_mut(), m.tank.as_deref(), prop.is_live()) {
            if let Some(a) = vm.g.actors.iter().position(|a| a.name == name) {
                let ty = crate::worlddamage::hit_type(kind, t.translation.distance(from), &attrs);
                vm.take_damage(a as u32, ty, dmg, !matches!(kind, HitKind::ByOthers | HitKind::EnemyExplosion));
            }
        }
        // knocked
        if let Some(Ok(mut v)) = prop.body.filter(|_| !scripted.contains(&e)).map(|b| bodies.get_mut(b)) {
            let push = (t.translation - from).normalize_or(Vec3::Y);
            v.linear += (push + Vec3::Y * 0.3) * (dmg * 0.4).clamp(1.0, 8.0) / MASS[m.weight.min(3) as usize].sqrt();
            if prop.dormant {
                prop.dormant = false;
                commands.entity(prop.body.unwrap()).try_insert((RigidBody::Dynamic, Sleeping { sleeping: false, ..default() }));
            }
        }
        if dmg < m.threshold || m.breaks.is_none() {
            continue;
        }
        // (broken once: several blasts in one frame, a volley's arrows, hit it only once more)
        let was = prop.health;
        prop.health = (prop.health - dmg).max(0.0);
        // a whale oil tank hurt: the scripts told (`DisSeqEvent_WhaleOilBattery`; burst by it,
        // "Destroyed" alone, our reading: the two lead to the same place)
        if let (Some(vm), true) = (vm.as_mut(), m.tank.is_some() && was > prop.health && prop.health > 0.0) {
            vm.tank_hurt(m.instance);
        }
        // its steps: every one whose health threshold it has fallen to, each heard by the
        // scripts in turn ("Broken 100%" for the last, "Broken 50%" for the one before it:
        // the steps after it, 0x00A34460), its last its break (0x00A284B0, decoded for this
        // rewrite)
        let taken = steps_taken(m, prop.health).max(prop.steps);
        let last = m.steps.len().saturating_sub(1);
        let breaks = if m.steps.is_empty() { was > 0.0 && prop.health <= 0.0 } else { taken > last && prop.steps <= last };
        for i in prop.steps..taken.min(last) {
            let st = &m.steps[i];
            break_pieces(&mut commands, &assets, st, t, &mut sfx, &mut noise, &mut fx);
            if let Some(bl) = &st.blast {
                tank_blasts.0.push((t.translation, bl.clone()));
            }
            tank_blasts.2.push((m.instance, last - i));
            if std::env::var("DH_PROP_LOG").is_ok() {
                info!("prop {} takes step {i} ({} health left)", m.name, prop.health);
            }
        }
        prop.steps = taken;
        if breaks {
            let t = *t;
            if let Some(pool) = m.pool {
                // a factory's tank: burst, and back to its pool
                if prop.live.take().is_some() {
                    if let Some(bl) = m.breaks.as_ref().and_then(|b| b.blast.clone()) {
                        tank_blasts.0.push((t.translation, bl));
                    }
                    if let Some(b) = &m.breaks {
                        break_pieces(&mut commands, &assets, b, &t, &mut sfx, &mut noise, &mut fx);
                    }
                    park(&mut commands, e, prop.body);
                    tank_events.burst.push((pool, t.translation));
                    if std::env::var("DH_PROP_LOG").is_ok() {
                        info!("factory tank {} burst at {:.1}", m.tank.as_deref().unwrap_or("?"), t.translation);
                    }
                }
                continue;
            }
            break_prop(&mut commands, &assets, m, e, &t, prop.body, &mut sfx, &mut noise, &mut fx, &mut tank_blasts);
        }
    }
}

/// How many of a breakable's steps its health has taken it through (`m_HealthThreshold`s).
fn steps_taken(m: &Movable, health: f32) -> usize {
    m.steps.iter().rposition(|s| health <= s.threshold).map_or(0, |i| i + 1)
}

/// The mesh of the last step taken that has one (`m_pStaticMesh`: the cracked boards).
#[derive(Component)]
struct StepShown(usize);

/// A step's mesh, in place of the level's.
#[derive(Component)]
struct StepPart;

/// A breakable shows the mesh of its last step taken (a loaded save's too, its steps caught up
/// with its health quietly).
fn prop_step_meshes(
    mut commands: Commands,
    level: Option<Res<LevelInfo>>,
    assets: Option<Res<GameAssets>>,
    mut props: Query<(Entity, &mut Prop, Option<&StepShown>, Option<&Children>)>,
    meshes: Query<(), (With<Mesh3d>, Without<StepPart>)>,
    parts: Query<(), With<StepPart>>,
) {
    let (Some(level), Some(assets)) = (level, assets) else { return };
    for (e, mut prop, shown, kids) in &mut props {
        let Some(m) = level.scene.movables.get(prop.index).filter(|m| m.steps.len() > 1) else { continue };
        let taken = steps_taken(m, prop.health).min(m.steps.len() - 1);
        if taken > prop.steps {
            prop.steps = taken;
        }
        let Some(want) = (0..prop.steps.min(m.steps.len() - 1)).rev().find(|&i| m.steps[i].mesh.is_some()) else { continue };
        if shown.is_some_and(|s| s.0 == want) {
            continue;
        }
        let Some((mesh, _)) = &m.steps[want].mesh else { continue };
        let Some(vis) = assets.prop_chunks.get(mesh) else { continue };
        // the level's mesh gives way to the step's
        if meshes.get(e).is_ok() {
            commands.entity(e).remove::<Mesh3d>();
        }
        for k in kids.into_iter().flatten() {
            if parts.get(*k).is_ok() {
                commands.entity(*k).despawn();
            } else if meshes.get(*k).is_ok() {
                commands.entity(*k).insert(Visibility::Hidden);
            }
        }
        commands.entity(e).insert(StepShown(want)).with_children(|c| {
            for (mh, mat) in &vis.parts {
                let mut p = c.spawn((StepPart, Mesh3d(mh.clone()), bevy::mesh::MeshTag(0)));
                mat.apply(&mut p);
            }
        });
    }
}

/// A factory's tank back in its pool: hidden, its body still and out of the way.
fn park(commands: &mut Commands, e: Entity, body: Option<Entity>) {
    commands.entity(e).try_insert(Visibility::Hidden);
    if let Some(b) = body {
        commands.entity(b).try_insert((RigidBody::Fixed, Transform::from_translation(PARK), Velocity::zero()));
    }
}

/// The scripts' factories make their tanks (Oil Drop): each its pool's next, put at the
/// spawn point and thrown (`WoTThrow`: the tripod launchers') to pass a few metres over where
/// Corvo stands and fall on past him, turning.
fn make_tanks(
    mut commands: Commands,
    vm: Option<ResMut<crate::kismet::Vm>>,
    level: Option<Res<LevelInfo>>,
    mut props: Query<(Entity, &mut Prop, &LevelInstance)>,
    player: Query<&Transform, With<Player>>,
) {
    let (Some(mut vm), Some(level)) = (vm, level) else { return };
    for (actor, pos, rot) in std::mem::take(&mut vm.tank_spawns) {
        let Some(&inst) = vm.g.actors.get(actor as usize).and_then(|a| a.instances.first()) else { continue };
        let Some((e, mut prop, _)) = props.iter_mut().find(|(_, _, li)| li.index == inst) else { continue };
        let Some(m) = level.scene.movables.get(prop.index) else { continue };
        if std::env::var("DH_PROP_LOG").is_ok() {
            info!("factory tank {} made at {pos:.1}", m.tank.as_deref().unwrap_or("?"));
        }
        prop.health = m.health.max(1.0);
        prop.live = Some(0.0);
        prop.settling = false;
        prop.thrown = false;
        // (turned as the spawn point is: a UE rotator, pitch / yaw / roll)
        let k = std::f32::consts::TAU / 65536.0;
        let turn = Quat::from_euler(EulerRot::YXZ, -rot[1] as f32 * k, rot[0] as f32 * k, rot[2] as f32 * k);
        commands.entity(e).try_insert(Visibility::Inherited);
        // (over Corvo, somewhere about him, in a second and a half to two)
        let r = |s: f32| (rand::random::<f32>() - 0.5) * s;
        let over = player.iter().next().map_or(pos, |t| t.translation) + Vec3::new(r(8.0), 5.0 + rand::random::<f32>() * 3.0, r(8.0));
        let secs = 1.6 + rand::random::<f32>() * 0.6;
        // (thrown by the scripts' own push where one lies through the spawn point: the Oil Rain
        // trial's wagons, `RB_LineImpulseActor`; else at Corvo)
        let pushed = vm.g.actors.iter().any(|a| {
            a.line_impulse.is_some_and(|li| {
                let dir = Vec3::new(li[0], li[1], li[2]).normalize_or(Vec3::X);
                let to = pos - Vec3::from(a.position);
                let t = to.dot(dir);
                (-0.3..=li[3] + 0.3).contains(&t) && (to - dir * t).length() < 0.3
            })
        });
        let throw = if pushed { Vec3::ZERO } else { (over - pos) / secs + Vec3::Y * 0.5 * 9.81 * secs };
        if let Some(b) = prop.body {
            let spin = Vec3::new(r(1.0), r(1.0), r(1.0)) * 2.0;
            commands.entity(b).try_insert((
                RigidBody::Dynamic,
                Transform::from_translation(pos + turn * prop.offset).with_rotation(turn),
                Velocity { linear: throw, angular: spin },
                Sleeping::disabled(),
                GravityScale(1.0),
            ));
        }
    }
}

/// A factory's tank not shot down in time (it fell past, or into the water) is missed: back to
/// its pool.
fn tank_misses(mut commands: Commands, time: Res<Time>, mut props: Query<(Entity, &mut Prop)>, mut events: ResMut<TankEvents>) {
    for (e, mut prop) in &mut props {
        let Some(t) = prop.live.as_mut() else { continue };
        *t += time.delta_secs();
        if *t > TANK_LIFE {
            prop.live = None;
            park(&mut commands, e, prop.body);
            events.missed += 1;
            if std::env::var("DH_PROP_LOG").is_ok() {
                info!("factory tank missed");
            }
        }
    }
}

/// The loose props' looks follow their bodies; pieces fade away.
fn sync_props(
    mut commands: Commands,
    time: Res<Time>,
    props: Query<(&Prop, Entity)>,
    bodies: Query<&Transform, Without<Prop>>,
    mut visuals: Query<&mut Transform, With<Prop>>,
    mut chunks: Query<(Entity, &mut Chunk)>,
) {
    for (prop, e) in &props {
        let Some(Ok(bt)) = prop.body.map(|b| bodies.get(b)) else { continue };
        if let Ok(mut t) = visuals.get_mut(e) {
            let at = bt.translation - bt.rotation * prop.offset;
            if t.translation != at || t.rotation != bt.rotation {
                t.translation = at;
                t.rotation = bt.rotation;
            }
        }
    }
    for (e, mut c) in &mut chunks {
        c.0 -= time.delta_secs();
        if c.0 <= 0.0 {
            commands.entity(e).despawn();
        }
    }
}
