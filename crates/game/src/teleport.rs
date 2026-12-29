//! The Whalers' Teleport Spell as it is seen (`Twk_Inv_Assassin`'s `DisTweaks_NPCTeleportSpell`,
//! its workings as roshan's r614/blink research decoded them): where it stands the caster burns
//! away over `m_fDisappearanceFadeOutTime` (its skin's `m_ScalarParameterName`, `F_Firy_Amount`,
//! from 1 to 0, below which its mask leaves nothing), ash flying from its spine and limbs
//! (`m_BoneSpecificDisappearanceFXs`), is nowhere for the spell's delay (`m_TeleportDelay`, 0, or
//! the scripts' `m_fReappearanceDelay`), and comes together where it is going over
//! `m_fReappearanceFadeInTime` (`m_BoneSpecificReappearanceFXs`). It does nothing else meanwhile.
//! Before, it was in one place and the next frame in the other, a puff at its feet.
//!
//! Whalers cast it in a fight (`assassin.rs`), Daud's summoned one as it goes (`summon.rs`), and the
//! level scripts have them do it (`DisSeqAct_NPCDoTeleportSpell`): their dead are taken away so, as
//! the assassins killed over the Empress are. `DH_WHALER_LOG`.

use crate::audio::PostEvent;
use crate::level::LevelInfo;
use crate::npc::{Npc, NpcPart, NpcRig};
use crate::particles::SpawnEffect;
use crate::ue3mat::Ue3Material;
use crate::GameState;
use bevy::prelude::*;
use std::collections::HashMap;

pub struct TeleportPlugin;

impl Plugin for TeleportPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Teleported>().init_resource::<Fiery>().add_systems(OnExit(GameState::InGame), |mut f: ResMut<Fiery>| *f = Fiery::default()).add_systems(
            Update,
            (teleporting, burn_skins).chain().after(crate::assassin::WhalerSet).after(crate::npc::npc_brain).before(crate::npc::npc_move).run_if(in_state(GameState::InGame)),
        );
    }
}

/// The spell's two ends, for the level scripts (`DisSeqEvent_TeleportSpell`: Disappearance as it
/// starts, Reappearance as it is there).
#[derive(Message, Clone, Copy)]
pub struct Teleported {
    pub spawner: u32,
    pub there: bool,
}

/// `m_fDisappearanceFadeOutTime`, `m_fReappearanceFadeInTime`.
const FADE: (f32, f32) = (0.45, 0.3);
/// Its skin's burning parameter (`m_ScalarParameterName`).
const PARAM: &str = "F_Firy_Amount";
/// The bones the ash flies from (`m_BoneSpecific...FXs`: `Assassins_..._Spine_01` on the first,
/// `..._LegArm_01` on the rest).
const BONES: [&str; 9] =
    ["spine_0_jnt", "upper_arm_R_jnt", "lower_arm_R_jnt", "upper_arm_L_jnt", "lower_arm_L_jnt", "upper_leg_R_jnt", "lower_leg_R_jnt", "upper_leg_L_jnt", "lower_leg_L_jnt"];

/// Where one casting the spell is to be.
#[derive(Clone, Copy)]
pub enum To {
    /// its centre there, turned so (unset: as it was)
    Spot(Vec3, Option<f32>),
    /// nowhere: gone for good
    Nowhere,
}

/// One casting the Teleport Spell.
#[derive(Component)]
pub struct Teleporting {
    to: To,
    /// nowhere for so long
    delay: f32,
    /// where it comes to is its home from then on
    home: bool,
    /// the script that has it do so (`DisSeqAct_NPCDoTeleportSpell`), told how it went
    op: Option<u32>,
    /// whatever slows the world (the op's `m_bAlwaysOutOfBendTime`)
    unbent: bool,
    t: f32,
    stage: Stage,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    Cast,
    Going,
    Nowhere,
    Coming,
}

impl Teleporting {
    pub fn new(to: To, delay: f32, home: bool, op: Option<u32>) -> Self {
        Teleporting { to, delay: delay.max(0.0), home, op, unbent: false, t: 0.0, stage: Stage::Cast }
    }

    pub fn unbent(self, unbent: bool) -> Self {
        Teleporting { unbent, ..self }
    }

    /// The script having it do so.
    pub fn op(&self) -> Option<u32> {
        self.op
    }

    /// Not yet gone (it can still be called off).
    pub fn here(&self) -> bool {
        matches!(self.stage, Stage::Cast | Stage::Going)
    }

    /// How much of it is there (its skin's parameter).
    fn amount(&self) -> f32 {
        match self.stage {
            Stage::Cast => 1.0,
            Stage::Going => 1.0 - (self.t / FADE.0).min(1.0),
            Stage::Nowhere => 0.0,
            Stage::Coming => (self.t / FADE.1).min(1.0),
        }
    }
}

/// A character's skin as it burns away: each part's own material and its copy.
#[derive(Component, Default)]
struct Burning(Vec<(Entity, Handle<Ue3Material>, Handle<Ue3Material>)>);

/// The burning parameter's slots by shader map (none: a skin without it).
#[derive(Resource, Default)]
struct Fiery(Option<HashMap<u32, Vec<usize>>>);

#[allow(clippy::type_complexity)]
fn teleporting(
    mut commands: Commands,
    time: Res<Time>,
    tc: Res<crate::gameplay::TimeControl>,
    mut q: Query<(Entity, &mut Teleporting, &mut Npc, &mut Transform, &mut Visibility, &NpcRig)>,
    vm: Option<ResMut<crate::kismet::Vm>>,
    (mut sfx, mut fx, mut told): (MessageWriter<PostEvent>, MessageWriter<SpawnEffect>, MessageWriter<Teleported>),
) {
    if q.is_empty() {
        return;
    }
    let mut vm = vm;
    let log = std::env::var("DH_WHALER_LOG").is_ok();
    for (e, mut tp, mut npc, mut t, mut vis, rig) in &mut q {
        let mut ash = |names: [&'static str; 2]| {
            for (i, b) in BONES.iter().enumerate() {
                if let Some(j) = rig.joint(b) {
                    fx.write(SpawnEffect { follow: Some(j), turn: true, secs: 2.0, ..SpawnEffect::at(names[(i > 0) as usize], Vec3::ZERO) });
                }
            }
        };
        tp.t += time.delta_secs() * if tp.unbent { 1.0 } else { tc.npc_scale(npc.out_of_bend) };
        let alive = !npc.is_down();
        if alive {
            npc.blinking = true;
            npc.velocity = Vec3::ZERO;
            npc.target = None;
        }
        // (struck down as it goes: it stays)
        if !alive && tp.here() && matches!(tp.to, To::Spot(..)) {
            commands.entity(e).try_remove::<Teleporting>();
            if let (Some(op), Some(vm)) = (tp.op, vm.as_mut()) {
                vm.went(op, npc.spawner, 2);
            }
            continue;
        }
        match tp.stage {
            Stage::Cast => {
                sfx.write(PostEvent::named("AI_Assassin_Pwr_Teleport_Start", Some(t.translation)));
                ash(["assassin_vanish", "assassin_vanish_limb"]);
                told.write(Teleported { spawner: npc.spawner, there: false });
                commands.entity(e).try_insert(Burning::default());
                (tp.stage, tp.t) = (Stage::Going, 0.0);
            }
            Stage::Going if tp.t >= FADE.0 => {
                *vis = Visibility::Hidden;
                if log {
                    info!("whaler {} is gone from {:.1}", npc.name, t.translation);
                }
                (tp.stage, tp.t) = (Stage::Nowhere, 0.0);
            }
            Stage::Nowhere if tp.t >= tp.delay => match tp.to {
                To::Nowhere => {
                    // (nothing left to find)
                    npc.corpse = true;
                    commands.entity(e).try_remove::<(Teleporting, bevy_rapier3d::prelude::Collider)>();
                    if let (Some(op), Some(vm)) = (tp.op, vm.as_mut()) {
                        vm.went(op, npc.spawner, 1);
                    }
                }
                To::Spot(at, yaw) => {
                    t.translation = at;
                    if let Some(y) = yaw {
                        npc.yaw = y;
                        t.rotation = Quat::from_rotation_y(y);
                    }
                    npc.nav = Default::default();
                    if tp.home {
                        npc.home = at;
                    }
                    *vis = Visibility::Inherited;
                    sfx.write(PostEvent::named("AI_Assassin_Pwr_Teleport_End", Some(at)));
                    ash(["assassin_appear", "assassin_appear_limb"]);
                    told.write(Teleported { spawner: npc.spawner, there: true });
                    if log {
                        info!("whaler {} is at {at:.1}", npc.name);
                    }
                    (tp.stage, tp.t) = (Stage::Coming, 0.0);
                }
            },
            Stage::Coming if tp.t >= FADE.1 => {
                npc.blinking = false;
                commands.entity(e).try_remove::<Teleporting>();
                if let (Some(op), Some(vm)) = (tp.op, vm.as_mut()) {
                    vm.went(op, npc.spawner, 1);
                }
            }
            _ => {}
        }
    }
}

/// The skins of those burning away or coming together: each part drawn with a copy of its own
/// material, its lights' passes with it, till the spell is over.
#[allow(clippy::type_complexity)]
fn burn_skins(
    mut commands: Commands,
    level: Option<Res<LevelInfo>>,
    mut fiery: ResMut<Fiery>,
    mut materials: ResMut<Assets<Ue3Material>>,
    mut q: Query<(Entity, &mut Burning, Option<&Teleporting>)>,
    children: Query<&Children>,
    mut skins: Query<&mut MeshMaterial3d<Ue3Material>>,
    parts: Query<(), With<NpcPart>>,
) {
    if q.is_empty() {
        return;
    }
    let Some(level) = level else { return };
    let slots = fiery.0.get_or_insert_with(|| {
        let of = |names: &[String]| names.iter().enumerate().filter(|(_, n)| *n == PARAM).map(|(i, _)| i).collect::<Vec<_>>();
        level.scene.materials.iter().filter_map(|m| m.ue3.as_ref()).map(|u| (u.map, of(&u.param_names))).filter(|(_, s)| !s.is_empty()).collect()
    });
    for (e, mut b, tp) in &mut q {
        let Some(tp) = tp else {
            for (part, own, _) in &b.0 {
                if let Ok(mut m) = skins.get_mut(*part) {
                    m.0 = own.clone();
                }
            }
            commands.entity(e).try_remove::<Burning>();
            continue;
        };
        if b.0.is_empty() {
            for c in children.iter_descendants(e) {
                if parts.get(c).is_err() {
                    continue;
                }
                let Ok(mut skin) = skins.get_mut(c) else { continue };
                let Some(m) = materials.get(&skin.0).filter(|m| slots.contains_key(&m.map)).cloned() else { continue };
                let copy = materials.add(m);
                let own = std::mem::replace(&mut skin.0, copy.clone());
                b.0.push((c, own, copy));
            }
        }
        let amount = Vec4::splat(tp.amount());
        for (part, _, copy) in &b.0 {
            let passes = children.get(*part).into_iter().flatten().filter_map(|c| skins.get(*c).ok()).map(|m| m.0.clone());
            for h in std::iter::once(copy.clone()).chain(passes) {
                let Some(mut m) = materials.get_mut(&h) else { continue };
                for s in slots.get(&m.map).into_iter().flatten() {
                    if let Some(p) = m.params.p.get_mut(*s) {
                        *p = amount;
                    }
                }
            }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_burns_away_and_comes_together_again() {
        let mut tp = Teleporting::new(To::Nowhere, -1.0, false, None);
        assert_eq!((tp.amount(), tp.delay, tp.here()), (1.0, 0.0, true));
        (tp.stage, tp.t) = (Stage::Going, FADE.0 * 0.5);
        assert!((tp.amount() - 0.5).abs() < 1e-6);
        (tp.stage, tp.t) = (Stage::Nowhere, 0.0);
        assert!(tp.amount() == 0.0 && !tp.here());
        (tp.stage, tp.t) = (Stage::Coming, FADE.1 * 2.0);
        assert_eq!(tp.amount(), 1.0);
    }
}
