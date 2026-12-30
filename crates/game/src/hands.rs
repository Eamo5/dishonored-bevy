//! Corvo's hands put away and drawn again. Holding Use with nothing before him to use puts away the
//! sword and what is in the left hand (`Twk_Pawn_PlayerInput`'s `m_fUnequipButtonTime`, 0.3 s; never
//! back up so, its `m_bAllowHoldToReequip` off): he walks a tenth faster
//! (`m_SwordUnsheathedSpeedFactor`), and the Boyles' guests stop asking him to. Attacking or using
//! the left hand draws both and does no more; blocking draws them at once ready. While they are
//! still going down (`Sword_Ready_UnEquip`) only the hand asked for comes up again, and one taken
//! from the wheel or by its key comes with the sword (`DisEquipUsageInfo.m_iReequipSlot`: each hand
//! remembers its own). The scripts empty them too, each its own (`DisSeqAct_EquipItemType`
//! `DishonoredItemEmpty`). Before, there was no putting anything away, and the left hand stayed up
//! where the scripts empty both, all through the Hound Pits.

use crate::bindings::{Act, Bindings};
use crate::gameplay::PlayerStats;
use crate::powers::{Power, PowerEquipped, Powers};
use crate::GameState;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

pub struct HandsPlugin;

impl Plugin for HandsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Hands>()
            .add_systems(OnEnter(GameState::InGame), |mut h: ResMut<Hands>| *h = Hands::default())
            .add_systems(Update, talk_hands.before(hands).run_if(in_state(GameState::InGame)))
            .add_systems(Update, hands.after(crate::gadgets::grenade_focus).before(crate::combat::sword_input).before(crate::powers::script_shortcuts).run_if(in_state(GameState::InGame)));
    }
}

/// `m_fUnequipButtonTime`.
const HOLD: f32 = 0.3;
/// How long the sword takes going down (`Sword_Ready_UnEquip`).
const GOING_DOWN: f32 = 1.5;

/// Use held with nothing to use, and how long ago the hands were put away.
#[derive(Resource, Debug)]
pub struct Hands {
    held: Option<f32>,
    away: f32,
    /// the press that drew them, while it is held: it does nothing more
    spent: Option<Act>,
}

impl Default for Hands {
    fn default() -> Self {
        Hands { held: None, away: f32::MAX, spent: None }
    }
}

/// What keeps Corvo's hands from being put away.
#[derive(SystemParam)]
pub struct Busy<'w> {
    paused: Res<'w, crate::hud::Paused>,
    focus: Res<'w, crate::interact::InteractFocus>,
    held: Res<'w, crate::props::Held>,
    carry: Res<'w, crate::carry::Carry>,
    climb: Res<'w, crate::climb::Climb>,
    swim: Res<'w, crate::swim::Swim>,
    zoom: Res<'w, crate::zoom::Zoom>,
    peek: Res<'w, crate::keyhole::Peek>,
    choice: Res<'w, crate::choice::Choice>,
    possession: Res<'w, crate::possession::Possession>,
}

impl Busy<'_> {
    /// Something else takes Use.
    fn uses(&self) -> bool {
        self.stops() || self.focus.0 || !self.focus.2.is_empty() || self.climb.on.is_some() || self.zoom.level > 0 || self.peek.at.is_some()
    }

    /// No hand to draw.
    fn stops(&self) -> bool {
        self.paused.0 || self.held.busy() || self.carry.carrying() || self.swim.swimming() || self.choice.pending.is_some() || self.possession.host.is_some()
    }
}

/// Both hands (those with something in them) put away.
pub fn put_away(stats: &mut PlayerStats, powers: &mut Powers) {
    if !stats.unarmed {
        stats.sheathed = true;
    }
    if powers.selected != Power::Empty {
        powers.put_away = Some(powers.selected);
        powers.selected = Power::Empty;
        powers.aiming = false;
    }
}

/// A conversation that holds Corvo empties his hands (his powers with them), and gives back what it
/// took as it lets him go (`StatePlayerMasterInDialog`, 0x00A73720, 0x00A739F0).
fn talk_hands(cine: Res<crate::script_world::Cinematic>, mut stats: ResMut<PlayerStats>, mut powers: ResMut<Powers>, mut took: Local<Option<(bool, bool)>>) {
    match (cine.talking(), *took) {
        (true, None) => {
            let had = (!stats.unarmed && !stats.sheathed, powers.selected != Power::Empty);
            if had.0 || had.1 {
                stats.sheath_at_once = false;
                put_away(&mut stats, &mut powers);
            }
            *took = Some(had);
        }
        (false, Some((sword, left))) => {
            if sword {
                stats.sheathed = false;
                stats.sheath_at_once = false;
            }
            if let Some(p) = powers.put_away.filter(|p| left && p.owned(&stats)) {
                powers.put_away = None;
                powers.selected = p;
            }
            *took = None;
        }
        _ => {}
    }
}

/// Which hands an act draws: (the sword, the left).
fn draws(act: Act, going_down: bool) -> (bool, bool) {
    let sword = act != Act::Secondary;
    (sword || !going_down, !sword || !going_down)
}

#[allow(clippy::too_many_arguments)]
fn hands(
    time: Res<Time>,
    mut bind: ResMut<Bindings>,
    mut st: ResMut<Hands>,
    mut stats: ResMut<PlayerStats>,
    mut powers: ResMut<Powers>,
    busy: Busy,
    cursor: Single<&bevy::window::CursorOptions>,
    scripted: Option<Res<crate::script::Scripted>>,
    player: Query<&crate::player::Player>,
    mut equipped: MessageWriter<PowerEquipped>,
    mut sfx: MessageWriter<crate::audio::PostEvent>,
) {
    st.away += time.delta_secs();
    if let Some(a) = st.spent {
        if bind.pressed(a) {
            bind.spend(a);
        } else {
            st.spent = None;
        }
    }
    let locked = player.single().map_or(true, |p| p.locked);
    let grabbed = cursor.grab_mode != bevy::window::CursorGrabMode::None || scripted.is_some();
    // one taken from the wheel or by its key: the sword with it
    if powers.put_away.is_some() && powers.selected != Power::Empty {
        powers.put_away = None;
        stats.sheathed = false;
        stats.sheath_at_once = false;
    }
    if stats.dead || !grabbed || locked {
        st.held = None;
        return;
    }
    // put away
    let full = !stats.unarmed && !stats.sheathed || powers.selected != Power::Empty;
    if bind.just_pressed(Act::Use) {
        st.held = (!busy.uses() && !powers.aiming && powers.cooking.is_none()).then_some(0.0);
    }
    if !bind.pressed(Act::Use) {
        st.held = None;
    }
    if let Some(t) = st.held.as_mut() {
        *t += time.delta_secs();
        if *t >= HOLD {
            st.held = None;
            if full && !busy.stops() {
                stats.sheath_at_once = false;
                put_away(&mut stats, &mut powers);
                st.away = 0.0;
                info!("hands put away");
            }
        }
        return;
    }
    // drawn again
    if busy.stops() || !stats.sheathed && powers.put_away.is_none() {
        return;
    }
    let act = [(Act::Primary, stats.sheathed), (Act::Block, stats.sheathed), (Act::Secondary, powers.put_away.is_some())].into_iter().find(|(a, mine)| *mine && bind.just_pressed(*a)).map(|a| a.0);
    if let Some(act) = act {
        let (sword, left) = draws(act, st.away < GOING_DOWN);
        if sword && stats.sheathed {
            stats.sheathed = false;
            stats.sheath_at_once = act == Act::Block;
        }
        if let Some(p) = powers.put_away.filter(|_| left) {
            powers.put_away = None;
            if p.owned(&stats) {
                powers.selected = p;
                equipped.write(PowerEquipped(p));
                sfx.write(crate::audio::PostEvent::named(if p.key().is_some() { "Snd_Power_Switch" } else { "Snd_Power_Equip" }, None));
            }
        }
        st.away = f32::MAX;
        // (the guard's held, it comes up)
        if act != Act::Block {
            bind.spend(act);
            st.spent = Some(act);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_asked_for_as_they_go_down_comes_up_alone() {
        assert_eq!(draws(Act::Primary, true), (true, false));
        assert_eq!(draws(Act::Secondary, true), (false, true));
        assert_eq!(draws(Act::Primary, false), (true, true));
        assert_eq!(draws(Act::Secondary, false), (true, true));
        assert_eq!(draws(Act::Block, false), (true, true));
    }

    #[test]
    fn each_hand_remembers_its_own() {
        let mut stats = PlayerStats::default();
        let mut powers = Powers::default();
        powers.selected = Power::Blink;
        put_away(&mut stats, &mut powers);
        assert!(stats.sheathed && powers.selected == Power::Empty && powers.put_away == Some(Power::Blink));
        // (emptied again, what it held is kept)
        put_away(&mut stats, &mut powers);
        assert_eq!(powers.put_away, Some(Power::Blink));
    }
}
