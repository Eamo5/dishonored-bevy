//! The people the story can't go on without (`DisTweaks_NPCPlotSettings`, their type's
//! `m_pPlotSettingsTweak`): the loyalists at the Hound Pits, Samuel at his boat, Martin in the
//! pillory, Emily, Daud's Billie Lurk. One dead (`m_GameOverWhenDead`), turned on Corvo by what he
//! did (`m_GameOverWhenHostileToPlayer`) or with him in its body
//! (`m_GameOverWhenPossessedByPlayer`) ends the game `m_fDelay` seconds later, with its words ("The
//! Loyalist Conspiracy is dissolved"); so do some kinds of damage of themselves
//! (`m_DamageTypesThatCauseGameOver`: a sleep dart, rats' bites). The scripts' own endings
//! (`DisSeqAct_GameOver`, its `m_fDelay` too) come through here.

use crate::gameplay::{HitKind, NpcHit, PlayerStats};
use crate::kismet::Vm;
use crate::level::LevelInfo;
use crate::npc::{Mode, Npc};
use crate::possession::Possession;
use crate::script_world::SpawnerOverrides;
use crate::GameState;
use bevy::prelude::*;
use dhcook::format::PlotSettings;

pub struct PlotPlugin;

impl Plugin for PlotPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (watch, end).chain().run_if(in_state(GameState::InGame)));
    }
}

/// What became of one of them.
#[derive(Default, Clone, Copy)]
struct Fate {
    dead: bool,
    /// Corvo's enemy by what he did to it or before it, or choked out by him
    turned: bool,
    possessed: bool,
    /// struck by damage of this class
    struck: Option<&'static str>,
}

/// How that ends the game, if it does: in how long, and the words.
fn ending(p: &PlotSettings, f: Fate) -> Option<(f32, String)> {
    let by_blow = f.struck.is_some_and(|s| p.damage.iter().any(|d| d == s));
    (f.dead.then(|| p.dead.clone()).flatten())
        .or_else(|| (f.turned || by_blow).then(|| p.hostile.clone()).flatten())
        .or_else(|| by_blow.then(|| p.dead.clone()).flatten())
        .or_else(|| f.possessed.then(|| p.possessed.clone()).flatten())
}

fn watch(level: Option<Res<LevelInfo>>, vm: Option<ResMut<Vm>>, npcs: Query<(Entity, &Npc)>, mut hits: MessageReader<NpcHit>, stances: Res<SpawnerOverrides>, possession: Res<Possession>, stats: Res<PlayerStats>) {
    let (Some(level), Some(mut vm)) = (level, vm) else {
        hits.clear();
        return;
    };
    let struck: Vec<(Entity, HitKind)> = hits.read().map(|h| (h.npc, h.kind)).collect();
    if vm.ending.is_some() || stats.dead {
        return;
    }
    for (e, n) in &npcs {
        let Some(plot) = n.npc_type.and_then(|t| level.scene.npc_types.get(t as usize)).and_then(|t| t.plot.as_ref()) else { continue };
        // (a body from the start, or one the scripts killed themselves, is their story)
        if n.corpse || n.scripted_death {
            continue;
        }
        let kind = |k: HitKind| struck.iter().any(|s| s.0 == e && s.1 == k);
        let fate = Fate {
            dead: n.mode == Mode::Dead,
            turned: n.enemy && stances.provoked.contains(&n.spawner) || kind(HitKind::Choke),
            possessed: possession.host == Some(e),
            struck: if kind(HitKind::SleepDart) {
                Some("DisDamageType_Arrow_Sleep")
            } else if kind(HitKind::Rats) {
                Some("DishonoredDamageType_Bite")
            } else {
                None
            },
        };
        if let Some((delay, words)) = ending(plot, fate) {
            info!("the story can't go on without {} ({}): over in {delay} s, \"{words}\"", n.name, n.pawn);
            vm.ending = Some((delay, words));
            return;
        }
    }
}

/// The ending awaited comes.
fn end(vm: Option<ResMut<Vm>>, mut stats: ResMut<PlayerStats>, time: Res<Time>) {
    let Some(mut vm) = vm else { return };
    let Some((left, _)) = &mut vm.ending else { return };
    *left -= time.delta_secs();
    if *left > 0.0 {
        return;
    }
    let words = vm.ending.take().map(|e| e.1);
    if !stats.dead {
        stats.dead = true;
        stats.game_over = words;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loyalists_fate_ends_the_game_with_its_words() {
        let loyalist = PlotSettings {
            hostile: Some((3.0, "hostilities".into())),
            dead: Some((3.0, "dissolved".into())),
            possessed: Some((3.0, "possessed".into())),
            damage: vec!["DishonoredDamageType_Bite".into(), "DisDamageType_Arrow_Sleep".into()],
            keep_body: false,
        };
        let words = |p: &PlotSettings, f: Fate| ending(p, f).map(|e| e.1);
        assert_eq!(words(&loyalist, Fate::default()), None);
        assert_eq!(words(&loyalist, Fate { dead: true, turned: true, ..Default::default() }).as_deref(), Some("dissolved"));
        assert_eq!(words(&loyalist, Fate { turned: true, ..Default::default() }).as_deref(), Some("hostilities"));
        assert_eq!(words(&loyalist, Fate { struck: Some("DisDamageType_Arrow_Sleep"), ..Default::default() }).as_deref(), Some("hostilities"));
        assert_eq!(words(&loyalist, Fate { possessed: true, ..Default::default() }).as_deref(), Some("possessed"));
        // (one of Daud's assassins may die, but not be turned on him; a target, anything)
        let assassin = PlotSettings { dead: None, ..loyalist.clone() };
        assert_eq!(words(&assassin, Fate { dead: true, ..Default::default() }), None);
        assert_eq!(words(&PlotSettings { keep_body: true, ..Default::default() }, Fate { dead: true, turned: true, possessed: true, struck: Some("DishonoredDamageType_Bite") }), None);
    }
}