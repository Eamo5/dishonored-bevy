//! Cooked cache format shared between the cooker and the game.
//! All spatial data is already converted to Bevy space (Y-up, right-handed, meters).

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;

// 103: retain unmatched-rig timelines and zero-track animation sequences.
// 121: props' muzzles; the contact system's impact effects (`contact_fx`).
// 122: Blink's target markers (`blink_ground`, `blink_mantle`, `blink_fall` effects).
// 123: the characters' clips' effects and plague coughs; plague carriers; lights' `live`.
// 124: branches within conversations (random, in turn, story flags, conversations had).
// 125: branches' weights and turns; conversations' Interrupted and Player Walked Away ways,
//      near radius and blocking.
// 126: the player approach and loiter hooks' distances and times.
// 127: attention's distance to lose sight.
// 128: one-shot dialogue actors' speakers.
// 129: dialogue branches by a task's state and by objectives.
// 130: barks by their hooks' own names (`m_HookEnum`), with the lines of each output.
// 131: barks' graphs from their hooks to their lines.
// 132: dialogue branches by the speaker's suspicion, story group and possession.
// 158: spawners' flags from their class's defaults (travel spawners make nobody at the start).
// 159: scene keys laid out along their sequences' soiree markers (KTrack::AnimStretch).
// 160: scene sections' ways (KTrack::PinModes); the story packs' spawners and krusts.
pub const SCENE_VERSION: u32 = 163;

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Scene {
    /// The level's packages (the persistent level first) and what each holds: the level
    /// scripts stream some in and out (`LevelStreamingKismet`: the Hound Pits' scripts for
    /// each return from a mission).
    #[serde(default)]
    pub levels: Vec<LevelRange>,
    /// The level's music director settings.
    #[serde(default)]
    pub music: Option<MusicEvents>,
    /// How visible Corvo is (`Twk_PlayerVisibility`, the map's `m_pMapPlayerVisSettings`).
    #[serde(default)]
    pub player_vis: Option<PlayerVis>,
    /// Corvo's health effects (his combat tweak's `m_HealthEffects`)
    #[serde(default)]
    pub health_fx: Vec<HealthFx>,
    /// the lens effect as his eyes leave the water (`m_pWaterExitEffectTweaks`: particle
    /// system, life)
    #[serde(default)]
    pub water_exit_lens: Option<(u32, f32)>,
    /// Cube maps: the six face textures (+X, -X, +Y, -Y, +Z, -Z).
    #[serde(default)]
    pub cubes: Vec<[u32; 6]>,
    /// The level's reflection cube (`WorldInfo.mSceneReflection`, the shaders'
    /// `SceneReflectionTexture`; index into `cubes`).
    #[serde(default)]
    pub scene_reflection: Option<u32>,
    /// AI voices (barks).
    #[serde(default)]
    pub barks: Vec<BarkVoice>,
    /// Precomputed light volume samples (Lightmass), relative to the cache root.
    #[serde(default)]
    pub light_volume: Option<String>,
    /// The swarm rat character (index into `npc_types`).
    #[serde(default)]
    pub rat_type: Option<u32>,
    #[serde(default)]
    pub white_rat_material: Option<u32>,
    /// What a wall of light's dead are drawn with as they vanish (`Electric_Vanish_inst`).
    #[serde(default)]
    pub electrocuted_material: Option<u32>,
    /// What Shadow Kill's dead are drawn with as they burn away (`Shadow_kill_inst`).
    #[serde(default)]
    pub shadow_kill_material: Option<u32>,
    /// What a burning character's skin turns to (`Vfx_GamePlay.SpittingFire.Immolation_INST`: charred,
    /// its fire by `Fire_Amount`)
    #[serde(default)]
    pub immolation_material: Option<u32>,
    /// Security systems: walls of light, arc pylons, watchtowers, alarm bells and the whale
    /// oil receptacles and tanks that power them.
    #[serde(default)]
    pub security: Vec<Security>,
    /// Rat swarm spawners (`DisRatSpawner`): where the levels' rats come from
    #[serde(default)]
    pub rat_spawners: Vec<RatSpawner>,
    /// the rats that come for bodies left lying (`DisRatSwarmGlobalManager`), where the map has
    /// them (`m_bEnableRandomRatSwarm`)
    #[serde(default)]
    pub carrion_rats: Option<CarrionRats>,
    /// each NPC faction's enemies (`DisTweaks_Faction.m_EnemyFactions`)
    #[serde(default)]
    pub factions: std::collections::BTreeMap<String, Vec<String>>,
    /// and its allies (`m_AlliedFactions`): those allied to Corvo's are his friends, the rest
    /// that aren't his enemies neutral (the aim assist passes over his friends)
    #[serde(default)]
    pub allies: std::collections::BTreeMap<String, Vec<String>>,
    /// loadouts the level's scripts apply (`DisSeqAct_ApplyPlayerLoadout`)
    #[serde(default)]
    pub loadouts: Vec<LoadoutDef>,
    /// Corvo's arms before the Outsider's mark: the arms' materials with the untattooed skin
    /// (parallel to the player_arms type's `body_materials`)
    #[serde(default)]
    pub arms_no_mark: Vec<u32>,
    /// The other arms the scripts put on the player (`DisDLC07SeqAct_SetPlayerArmsMesh`: Daud
    /// bloodied in his dream, in an Overseer's coat at Coldridge): (mesh path, cooked mesh,
    /// materials), on the player skeleton
    #[serde(default)]
    pub arm_meshes: Vec<(String, u32, Vec<u32>)>,
    /// The musical Overseers' music box as a rig of its own (a "device" type: its crank, levers
    /// and lid animated by `Overseer_MusicBox_as`), on the maps that have them.
    #[serde(default)]
    pub music_box: Option<u32>,
    /// The held items' own rigs (device types, by prop name: the Heart's beat, the pistol's
    /// hammer, the crossbow's arms, string and bolt).
    #[serde(default)]
    pub prop_rigs: std::collections::BTreeMap<String, u32>,
    /// A body as rats leave it once they've begun on it (`NPC_Body_Eaten.Pwn_eaten`: its gory
    /// body and head), the character type it swaps to.
    #[serde(default)]
    pub eaten_body: Option<u32>,
    /// Door sounds by door actor name.
    #[serde(default)]
    pub doors: std::collections::HashMap<String, DoorSounds>,
    pub version: u32,
    pub name: String,
    pub packages: Vec<String>,
    pub meshes: Vec<MeshRef>,
    pub textures: Vec<TextureRef>,
    pub materials: Vec<MaterialDef>,
    pub instances: Vec<Instance>,
    pub lights: Vec<Light>,
    pub player_starts: Vec<PlayerStart>,
    pub spawners: Vec<Spawner>,
    /// its squads (`DishonoredMapInfo.m_SquadInfos`): the name, how many may stand at once, how
    /// many may ever come
    #[serde(default)]
    pub squads: Vec<(String, u32, u32)>,
    pub routes: Vec<Route>,
    pub pickups: Vec<Pickup>,
    pub volumes: Vec<Volume>,
    pub kill_y: f32,
    pub fog: Option<Fog>,
    /// every fog layer of the map
    #[serde(default)]
    pub fog_layers: Vec<FogLayer>,
    /// the river krusts (`DisRiverKrust`)
    #[serde(default)]
    pub krusts: Vec<Krust>,
    /// the hagfish of the flooded streets (`DisFish`)
    #[serde(default)]
    pub fish: Vec<Fish>,
    /// the doors' keyholes (the `KeyHole` socket of a `DisDoor`'s mesh)
    #[serde(default)]
    pub keyholes: Vec<Keyhole>,
    /// physics props and breakables (`DishonoredMovable`, `DishonoredBreakableNavBlock`)
    #[serde(default)]
    pub movables: Vec<Movable>,
    /// the factories' whale oil tanks (`TankPool`)
    #[serde(default)]
    pub tank_pools: Vec<TankPool>,
    /// taps and fountains (`DisWaterSource`)
    #[serde(default)]
    pub water_sources: Vec<WaterSource>,
    /// the Overseers' protective tunes played from the level (`DisProtectionTuneSource`)
    #[serde(default)]
    pub tune_sources: Vec<TuneSource>,
    /// the walkable polygons (the levels' `NavigationMeshBase`s)
    #[serde(default)]
    pub navmesh: NavMesh,
    /// lockers, chests, bins, hatches, levers, valves... (`DishonoredUsableObject`)
    #[serde(default)]
    pub usables: Vec<UsableObj>,
    /// tripwires and the launchers they set off (`DisTripwire`, `DisProjectileLauncher`)
    #[serde(default)]
    pub traps: Vec<Trap>,
    /// places rats keep away from (`DisRatRepulsor`)
    #[serde(default)]
    pub rat_repulsors: Vec<RatRepulsor>,
    /// the AI's places: guards' watch points, flee points, hideouts' access points, ambush
    /// points
    #[serde(default)]
    pub ai_markers: AiMarkers,
    /// the rooms and doorways of the sound propagation (`DishonoredAudioVolume`,
    /// `DishonoredAudioPortal`)
    #[serde(default)]
    pub reflections: Vec<Reflection>,
    #[serde(default)]
    pub lens_flares: Vec<LensFlareDef>,
    /// the Dunwall City Trials' scoring rule sets the level scripts use
    #[serde(default)]
    pub challenge_rules: Vec<RulesetDef>,
    #[serde(default)]
    pub audio_cells: Vec<AudioCell>,
    #[serde(default)]
    pub audio_portals: Vec<AudioPortal>,
    /// places characters stop at on their rounds (`DisNPCDistractor`)
    #[serde(default)]
    pub distractors: Vec<Distractor>,
    #[serde(default)]
    pub skeletons: Vec<SkeletonDef>,
    #[serde(default)]
    pub npc_types: Vec<NpcType>,
    /// Named gameplay meshes (weapons etc.) taken from the shared packages.
    #[serde(default)]
    pub props: Vec<PropDef>,
    /// Named gameplay particle effects (explosions, impacts, muzzle flashes): name and
    /// index into `particle_systems`
    #[serde(default)]
    pub effects: Vec<(String, u32)>,
    /// Named textures gameplay effects sample (Dark Vision's noise, the eyelid gradient):
    /// name and texture id
    #[serde(default)]
    pub game_textures: Vec<(String, u32)>,
    /// What interactable things are drawn over with while in reach and looked at (their tweaks'
    /// `m_HighLightMaterial`: `vfx_interactivity.interactivity_INST`, the golden rim)
    #[serde(default)]
    pub highlight_material: Option<u32>,
    /// The post-process graph's materials by name (`scene.materials`): vector fields,
    /// compositions, screen effects
    #[serde(default)]
    pub post_materials: Vec<(String, u32)>,
    /// Corvo's first-person clips' particle notifies (`AnimNotify_PlayParticleEffect`: the
    /// Mark's glow as he casts)
    #[serde(default)]
    pub arm_fx: Vec<ArmFx>,
    /// the stretches of Corvo's clips played in slow motion (the finishers')
    #[serde(default)]
    pub arm_bend: Vec<ArmBend>,
    /// a blade in flesh (`Dis_ContactSystem`'s sword against a body): its blood particle system,
    /// and the blood on the lens with how near (m) and how likely
    #[serde(default)]
    pub blade_blood: Option<BladeBlood>,
    /// the contact system's impact effects: what strikes (`DisContactType_Bullet`, `_Arrow`...,
    /// its name less the prefix), what it strikes (`Env_Stone`, `Body`, `Environment`...) and
    /// the particle system spawned there
    #[serde(default)]
    pub contact_fx: Vec<(String, String, u32)>,
    /// the contact system's decals, by what strikes and what is struck: each intersection's
    /// decal, and what it draws if it ever does (it has `m_Materials`)
    #[serde(default)]
    pub contact_decals: Vec<(String, String, Option<Decal>)>,
    /// the contact system's intersections of Corvo's sword (`Sword`) with what it strikes:
    /// their sounds
    #[serde(default)]
    pub sword_impacts: Vec<Impact>,
    /// the contact system's intersections of a dead body (`Corpse`) with what it strikes:
    /// their sounds and noises
    #[serde(default)]
    pub corpse_impacts: Vec<Impact>,
    /// the contact system's intersections of a thrown thing (`ThrownRock`: a character's rock,
    /// brick or broken bottle) with what it strikes: their sounds
    #[serde(default)]
    pub thrown_impacts: Vec<Impact>,
    /// the characters' clips that sever a limb (`DishonoredNotify_SeverLimb`: the beheading
    /// finishers)
    #[serde(default)]
    pub npc_severs: Vec<NpcSever>,
    /// what the clips' notifies mark (the blade trailing, the blow's zone, when the attack may
    /// be broken off), by anim set and clip
    #[serde(default)]
    pub clip_marks: Vec<ClipMarks>,
    /// the characters' ragdolls (their pawns' `m_pPhysicsAsset`), by `NpcType::ragdoll`
    #[serde(default)]
    pub ragdolls: Vec<RagdollDef>,
    /// Daud's summoned assassins (The Knife of Dunwall's Summon Assassin, by power level):
    /// spawners of their own, never started by the level
    #[serde(default)]
    pub summons: Vec<u32>,
    /// a severed limb's blood (`DisSeveredLimbInfo` `SLInfo_Default`)
    #[serde(default)]
    pub severed_limbs: Option<SeveredLimbs>,
    /// The post-process materials' parameter curves over time, by `post_materials` name
    /// (`MaterialInstanceTimeVarying`: the possession's eye opening and closing)
    #[serde(default)]
    pub post_curves: Vec<(String, Vec<PostCurve>)>,
    /// Animation sets (`anims/*.anim`) used by the NPC types.
    #[serde(default)]
    pub anim_sets: Vec<AnimSetRef>,
    /// The level scripts (Kismet sequences of the persistent level and its sublevels).
    #[serde(default)]
    pub kismet: Kismet,
    /// Arkane post-processing of the level (`WorldInfo.m_ArkDefaultPpSettings`).
    #[serde(default)]
    pub post: PostProcess,
    /// Cascade particle systems and the emitters placed in the level.
    #[serde(default)]
    pub particle_systems: Vec<ParticleSystemDef>,
    #[serde(default)]
    pub particles: Vec<ParticleInstance>,
    /// Wwise ambient sound emitters placed in the level
    #[serde(default)]
    pub ambient_sounds: Vec<AmbientSound>,
}

impl Scene {
    /// A door's data by its actor's name and an instance of it (sublevels may share a name:
    /// the later ones are keyed `name@package`).
    pub fn door(&self, actor: &str, instance: u32) -> Option<&DoorSounds> {
        self.levels
            .iter()
            .find(|l| instance >= l.instances.0 && instance < l.instances.1)
            .and_then(|l| self.doors.get(&format!("{actor}@{}", l.name)))
            .or_else(|| self.doors.get(actor))
    }
}

/// An `AkAmbientSound` actor: a Wwise event played at a position.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct AmbientSound {
    /// Wwise event name (its id is the FNV hash of the lower-cased name)
    pub event: String,
    pub position: [f32; 3],
    /// plays from level start (else started by the level scripts)
    pub auto_play: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ParticleSystemDef {
    pub name: String,
    pub emitters: Vec<EmitterDef>,
    /// where it is drawn among what is translucent (`DisTranslucencySortPriority`): `RANK_*`
    #[serde(default = "above_water")]
    pub rank: i8,
    /// already this far along as it starts (`WarmupTime`, s)
    #[serde(default)]
    pub warmup: f32,
    /// how long it waits once set off (`Delay`, from `DelayLow` with `bUseDelayRange`, s)
    #[serde(default)]
    pub delay: [f32; 2],
}

/// The orders translucent things are drawn in (`EDisTranslucencySortPriority`), by their place
/// from the water's and everything else's own: under it (-2, -1), over it (1, and particles' 2),
/// over everything (3). Those of one order go by their distance.
pub const RANK_ABOVE_WATER: i8 = 2;

fn above_water() -> i8 {
    RANK_ABOVE_WATER
}

fn is_zero(v: &i8) -> bool {
    *v == 0
}

/// A cooked UE3 raw distribution: lookup table sampled at `(t - start) * scale`; each entry
/// holds `chunk` floats (values, or minimums then maximums for random ops).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Dist {
    /// 1 none, 2 random (uniform between minimums and maximums), 3 extreme (one of them)
    pub op: u8,
    pub chunk: u8,
    pub scale: f32,
    pub start: f32,
    pub table: Vec<f32>,
    /// read from a parameter the game sets on the effect (`DistributionFloatParticleParameter`),
    /// the table its `Constant` for where it isn't set
    #[serde(default)]
    pub param: Option<DistParam>,
}

/// A distribution's parameter: its name, its `MinInput` / `MaxInput` mapped onto `MinOutput` /
/// `MaxOutput` (clamped), and how (`ParamMode`: 0 so, 1 its absolute value, 2 as it is).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct DistParam {
    pub name: String,
    pub input: [f32; 2],
    pub output: [f32; 2],
    pub mode: u8,
}

impl DistParam {
    /// The distribution's value for the parameter at `v`.
    pub fn map(&self, v: f32) -> f32 {
        match self.mode {
            2 => v,
            m => {
                let v = if m == 1 { v.abs() } else { v };
                let [lo, hi] = self.input;
                let k = if hi <= lo { 0.0 } else { (self.output[1] - self.output[0]) / (hi - lo) };
                self.output[0] + (v.clamp(lo, hi.max(lo)) - lo) * k
            }
        }
    }
}

/// A particle module: its class, distributions, and plain values (bools as 0/1).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ModuleDef {
    pub class: String,
    pub dists: std::collections::BTreeMap<String, Dist>,
    pub values: std::collections::BTreeMap<String, f32>,
    pub names: std::collections::BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct EmitterDef {
    pub name: String,
    pub material: u32,
    /// mesh particles (`ParticleModuleTypeDataMesh`)
    pub mesh: Option<u32>,
    /// the mesh's fixed turn (its type data's Pitch / Yaw / Roll), a Bevy-space quaternion
    #[serde(default)]
    pub mesh_rotation: Option<[f32; 4]>,
    pub required: ModuleDef,
    pub spawn: ModuleDef,
    /// bursts: when (s into the loop), the fewest and the most
    pub bursts: Vec<(f32, u32, u32)>,
    pub modules: Vec<ModuleDef>,
    /// the events it sends the level scripts (`ParticleModuleEventGenerator`: 0 a particle
    /// spawned, 1 one died, 2 one hit something) by name (`SeqEvent_ParticleEvent`'s outputs)
    #[serde(default)]
    pub events: Vec<(u8, String)>,
}

/// A particle system placed in the level (Bevy space).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ParticleInstance {
    pub system: u32,
    pub transform: [f32; 16],
    pub active: bool,
    /// metres, 0 = unlimited
    pub max_draw: f32,
    /// its own place in the drawing order, else its system's (`ParticleSystemDef::rank`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<i8>,
    /// its own warmup, else its system's
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warmup: Option<f32>,
    /// how fast its time runs (`CustomTimeDilation`)
    #[serde(default = "one")]
    pub pace: f32,
    /// not to be seen till the scripts show it (`bHidden`, `HiddenGame`)
    #[serde(default)]
    pub hidden: bool,
}

/// Arkane post-process parameters (defaults from `Default__WorldInfo`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct PostProcess {
    /// colour balance (cyan-red, magenta-green, yellow-blue) per tonal range
    pub shadows: [f32; 3],
    pub midtones: [f32; 3],
    pub highlights: [f32; 3],
    pub balance_opacity: f32,
    pub pre_desaturation: f32,
    pub post_desaturation: f32,
    pub exposure: f32,
    pub gamma: f32,
    pub film_grain: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub bloom: bool,
    pub bloom_tint: [f32; 3],
    pub bloom_threshold: f32,
    pub bloom_scale: f32,
    /// depth of field (metres)
    pub focus_distance: f32,
    pub in_focus_radius: f32,
    pub far_blur: f32,
    /// cooked with the settings' override flags read (older caches: without)
    #[serde(default)]
    pub flags_read: bool,
}

impl Default for PostProcess {
    fn default() -> Self {
        PostProcess {
            shadows: [0.0; 3],
            midtones: [0.0; 3],
            highlights: [0.0; 3],
            balance_opacity: 1.0,
            pre_desaturation: 0.0,
            post_desaturation: 0.0,
            exposure: 0.0,
            gamma: 1.0,
            film_grain: 0.0,
            brightness: 0.0,
            contrast: 0.0,
            bloom: true,
            bloom_tint: [1.0; 3],
            bloom_threshold: 0.0,
            bloom_scale: 1.0,
            focus_distance: 10.0,
            in_focus_radius: 3.0,
            far_blur: 0.0,
            flags_read: false,
        }
    }
}

impl PostProcess {
    /// These settings blended towards others' by a weight (the scripts' `m_fWeight`).
    pub fn toward(&self, to: &PostProcess, w: f32) -> PostProcess {
        let f = |a: f32, b: f32| a + (b - a) * w;
        let v = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|i| f(a[i], b[i]));
        PostProcess {
            shadows: v(self.shadows, to.shadows),
            midtones: v(self.midtones, to.midtones),
            highlights: v(self.highlights, to.highlights),
            balance_opacity: f(self.balance_opacity, to.balance_opacity),
            pre_desaturation: f(self.pre_desaturation, to.pre_desaturation),
            post_desaturation: f(self.post_desaturation, to.post_desaturation),
            exposure: f(self.exposure, to.exposure),
            gamma: f(self.gamma, to.gamma),
            film_grain: f(self.film_grain, to.film_grain),
            brightness: f(self.brightness, to.brightness),
            contrast: f(self.contrast, to.contrast),
            bloom: if w > 0.0 { to.bloom } else { self.bloom },
            bloom_tint: v(self.bloom_tint, to.bloom_tint),
            bloom_threshold: f(self.bloom_threshold, to.bloom_threshold),
            bloom_scale: f(self.bloom_scale, to.bloom_scale),
            focus_distance: f(self.focus_distance, to.focus_distance),
            in_focus_radius: f(self.in_focus_radius, to.in_focus_radius),
            far_blur: f(self.far_blur, to.far_blur),
            flags_read: to.flags_read,
        }
    }

    /// A cache cooked before the override flags were read: the fields whose flags are off by
    /// `ArkUberPpParameters`' defaults dropped where the settings hold no sensible value (the
    /// post-desaturation; a depth of field focused nowhere, all blurred: Eminent Domain's estate,
    /// whose level settings hold 100 % desaturation and a far blur from 0 m that its flags leave
    /// off, was drawn grey and blurred throughout).
    pub fn sanitized(mut self) -> Self {
        if !self.flags_read {
            self.post_desaturation = 0.0;
            if self.in_focus_radius <= 0.0 {
                self.far_blur = 0.0;
            }
        }
        self
    }
}

/// A package of the level and the ranges of the scene's lists it filled.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct LevelRange {
    pub name: String,
    /// loaded by the level scripts (else always)
    pub streamed: bool,
    pub instances: (u32, u32),
    pub spawners: (u32, u32),
    pub pickups: (u32, u32),
    /// its Kismet ops (`kismet.ops`)
    pub ops: (u32, u32),
    /// its volumes (`scene.volumes`: water, blocking, triggers)
    #[serde(default)]
    pub volumes: (u32, u32),
    /// its tripwires and launchers (`scene.traps`)
    #[serde(default)]
    pub traps: (u32, u32),
    /// its placed particle systems (`scene.particles`) and lights
    #[serde(default)]
    pub particles: (u32, u32),
    #[serde(default)]
    pub lights: (u32, u32),
}

/// Kismet sequence graphs: ops (events, actions, conditions, sub-sequences) and variables,
/// with their properties kept generically, plus the level actors they refer to.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Kismet {
    pub ops: Vec<KOp>,
    pub vars: Vec<KVar>,
    pub actors: Vec<KActor>,
    /// Mission objectives and their tasks, by object path.
    #[serde(default)]
    pub objectives: Vec<KObjective>,
    /// Dialogue actors (`DisDialogOneShot`, `DisSeqAct_DialogInputs` targets) and their trees.
    #[serde(default)]
    pub dialogs: Vec<KDialog>,
    /// Every dialogue tree of the levels (the one-shot actors' and the characters', which
    /// `DisSeqAct_DialogInputs` name in `m_pDialogTree`).
    #[serde(default)]
    pub dialog_trees: Vec<KDialogTree>,
    /// Matinee sequences (`InterpData` variables carry a "Matinee" index).
    #[serde(default)]
    pub matinees: Vec<KMatinee>,
    /// each package's ops (first, end), in package order
    #[serde(default)]
    pub level_ops: Vec<(u32, u32)>,
}

/// A matinee (UE3 InterpData): groups of keyframed tracks played on the actors linked to
/// the `SeqAct_Interp` by group name. Values are in UE units (positions) and degrees.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KMatinee {
    pub length: f32,
    pub groups: Vec<KInterpGroup>,
    /// director cuts: (time, camera group name)
    pub cuts: Vec<(f32, String)>,
    /// director fade (amount: 0 clear .. 1 black)
    pub fade: Vec<KCurvePoint>,
    /// how fast time goes (`InterpTrackSlomo`: 1 as ever)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slomo: Vec<KCurvePoint>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KInterpGroup {
    pub name: String,
    pub tracks: Vec<KTrack>,
    /// scripted scenes (Arkane "soirees"): the group marking where the character performs
    #[serde(default)]
    pub stage_mark: String,
    /// the player's group (`InterpGroupPlayer`): Corvo, whatever the bindings
    #[serde(default)]
    pub player: bool,
    /// the animation sets its animations come from (`GroupAnimSets`, object paths)
    #[serde(default)]
    pub anim_sets: Vec<String>,
    /// a character's group (`InterpGroupAI`)
    #[serde(default)]
    pub ai: bool,
    /// its character taken from the scene leaves the rest at it (`CanInterruptMatinee` false)
    #[serde(default)]
    pub keeps: bool,
    /// its character minds no blow while at it (`bDisableHitReact`)
    #[serde(default)]
    pub unhurt: bool,
    /// what becomes of its actor when the scene breaks off: nothing (0), hidden (1,
    /// `bHideOnInterrupt`: a cigarette, a cup), let fall (2, `bBecomeDynamicOnInterrupt`)
    #[serde(default)]
    pub left: u8,
}

/// A stretched scene key as `InterpTrackStretchAnimControl` plays it (0x00905740, as roshan's
/// r614/blink research decoded it): its sequence's soiree markers (`AnimNotify_SoireeAccent`,
/// `Apex`, `Loop`, `End`, `In`, `Out`) moved along the key by its `SoireeOffsets`; between them
/// the sequence stretched, the stretch ending at the End marker looped instead (as many whole
/// times as fit), the tail after the last marker stretched to the key's end (its
/// `AnimEndOffset`). Spans: (key time from, to, sequence time from, to), in the sequence's
/// seconds (the key's time times its rate).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct KStretch {
    pub len: f32,
    pub spans: Vec<[f32; 4]>,
}

impl KStretch {
    /// Lay a key out: its sequence's length and markers (kind 0-5 as `SoireeOffsets`, time),
    /// the key's start and end offsets and its markers' offsets.
    pub fn lay_out(seq_len: f32, markers: &[(usize, f32)], start: f32, end: f32, offsets: [f32; 6]) -> KStretch {
        let len = (seq_len - start - end).max(0.0);
        // (each marker where the key has it; never before one before it)
        let mut knots: Vec<(f32, f32, usize)> = vec![(0.0, start, usize::MAX)];
        let mut sorted: Vec<(usize, f32)> = markers.iter().copied().filter(|(_, t)| *t > start + 1e-4 && *t < seq_len + 1e-4).collect();
        sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut shift = 0.0f32;
        for (kind, t) in sorted {
            shift = shift.max(offsets.get(kind).copied().unwrap_or(0.0));
            let u = (t - start + shift).clamp(knots.last().unwrap().0, len);
            knots.push((u, t, kind));
        }
        if knots.last().is_some_and(|k| k.1 < seq_len - 1e-4) {
            knots.push((len, seq_len, usize::MAX));
        }
        let mut spans = Vec::new();
        for w in knots.windows(2) {
            let ((u0, s0, _), (u1, s1, kind)) = (w[0], w[1]);
            let (du, ds) = (u1 - u0, s1 - s0);
            if du <= 1e-4 {
                continue;
            }
            // (the stretch up to the End marker, held longer than it lasts: looped)
            if kind == 3 && ds > 1e-3 && du > ds * 1.01 {
                let n = (du / ds).round().max(1.0) as usize;
                let each = du / n as f32;
                for i in 0..n {
                    spans.push([u0 + each * i as f32, u0 + each * (i + 1) as f32, s0, s1]);
                }
            } else {
                spans.push([u0, u1, s0, s1]);
            }
        }
        KStretch { len, spans }
    }

    /// The sequence's time and its pace (sequence seconds a key second) `u` into the key (in
    /// its rate's seconds); none past its end.
    pub fn at(&self, u: f32) -> Option<(f32, f32)> {
        if u > self.len + 1e-3 {
            return None;
        }
        let sp = self.spans.iter().find(|s| u < s[1]).or(self.spans.last())?;
        let k = ((u - sp[0]) / (sp[1] - sp[0]).max(1e-5)).clamp(0.0, 1.0);
        Some(((sp[2] + (sp[3] - sp[2]) * k).max(0.0), (sp[3] - sp[2]) / (sp[1] - sp[0]).max(1e-5)))
    }
}

#[cfg(test)]
mod stretch_tests {
    use super::KStretch;

    #[test]
    fn a_key_held_past_its_end_marker_loops_and_ends_with_the_key() {
        // Ply_EmpressDeath_LastWords: Loop at 0, End at 2.7, the key 13.02 s (End moved 10.32)
        let k = KStretch::lay_out(2.7, &[(2, 0.0), (3, 2.7)], 0.0, -10.32, [0.0, 0.0, 0.0, 10.32, 0.0, 0.0]);
        assert!((k.len - 13.02).abs() < 1e-3);
        assert_eq!(k.spans.len(), 5, "13.02 / 2.7 rounds to five loops");
        let (s, pace) = k.at(2.604).unwrap();
        assert!(s < 0.05 && (pace - 2.7 / 2.604).abs() < 1e-3, "the second loop starts over: {s}");
        assert!(k.at(13.1).is_none(), "past its end the key plays nothing");
        // a plain key: the sequence once through
        let plain = KStretch::lay_out(5.0, &[], 0.0, 0.0, [0.0; 6]);
        assert_eq!(plain.at(2.5), Some((2.5, 1.0)));
        // a tail stretched past its last marker
        let tail = KStretch::lay_out(4.0, &[(4, 1.0)], 0.0, -4.0, [0.0; 6]);
        let (s, pace) = tail.at(5.0).unwrap();
        assert!((pace - 3.0 / 7.0).abs() < 1e-3 && (s - (1.0 + 4.0 * 3.0 / 7.0)).abs() < 1e-3);
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum KTrack {
    /// position / rotation (euler degrees: roll, pitch, yaw) curves; relative to the actor's
    /// initial placement unless `relative` is false (world)
    Move { pos: Vec<KCurvePoint>, rot: Vec<KCurvePoint>, relative: bool },
    /// fire the `SeqAct_Interp` output named after the event
    Event(Vec<(f32, String)>),
    /// the same, fired only playing forwards, backwards, or jumped over as they say
    /// (`bFireEventsWhenForwards`, `bFireEventsWhenBackwards`, `bFireEventsWhenJumpingForwards`)
    EventFlags(Vec<(f32, String)>, [bool; 3]),
    /// Wwise events
    Sound(Vec<(f32, String)>),
    /// show / hide the actor
    Visibility(Vec<(f32, bool)>),
    /// switch the actor (lights, particles) on / off
    Toggle(Vec<(f32, bool)>),
    /// the toggle track before it switches its actor off as its scene ends (`TermInstAction`
    /// `ETTA_Off`; the class's own, `ETTA_Nothing`, leaves it)
    ToggleEndsOff,
    /// a float property (e.g. a camera's FOVAngle)
    Float { prop: String, points: Vec<KCurvePoint> },
    /// skeletal animations: (start time, sequence, start offset, play rate, looping)
    Anim(Vec<(f32, String, f32, f32, bool)>),
    /// the stretched keys of the `Anim` track before it, one for each (`None`: its sequence
    /// wasn't found to lay it out)
    AnimStretch(Vec<Option<KStretch>>),
    /// how each key of the `Anim` track before it has its root bone's moving move the character
    /// (`m_MatineeRootMotionMode`): not (the mesh moves about it), its place, its speed; only
    /// where a key has one
    AnimRoot(Vec<u8>),
    /// how much of the `Anim` track before it shows over what lies beneath (its `FloatTrack`:
    /// the channel's weight on the original's `MatineeStackNode`; none: all of it)
    AnimWeight(Vec<KCurvePoint>),
    /// spoken lines: (time, Wwise event, subtitle)
    Dialog(Vec<(f32, String, String)>),
    /// a character turns to face a target (group name, or "Player"): (start, length, target)
    FaceTo(Vec<(f32, f32, String)>),
    /// a character walks to a target: (start, length, gait ("Walk", "Run"...), target)
    Locomotion(Vec<(f32, f32, String, String)>),
    /// the ways of the `Locomotion` track before it, key for key: how far from its target it
    /// stops (`m_fTargetStopDistance`, m), whether the scene waits for it to be there
    /// (`WaitForGoalReached`)
    LocoWays(Vec<(f32, bool)>),
    /// a character looks at a target: (start, length, target)
    LookAt(Vec<(f32, f32, String)>),
    /// the ways of the `LookAt` track before it, key for key: with what (`m_LookAtInfluence`: 0
    /// torso and head, 1 the head, 2 the eyes), how fast (`m_SpeedFactor`)
    LookAtWays(Vec<(u8, f32)>),
    /// a character's face plays facial animations (`InterpTrackFaceFX`: eyes closed asleep, or
    /// dying): (start, name)
    Face(Vec<(f32, String)>),
    /// the actor rides a bone of the target group's character: keys (time, attach (else
    /// detach), bone, offset (UE units), rotation (UE rotator))
    Attach { target: String, keys: Vec<(f32, bool, String, [f32; 3], [i32; 3])> },
    /// a soiree's sections (`InterpTrackSoireeControl`): (start, length, pin name) - a
    /// distraction repeats its "Loop" so many times
    Pins(Vec<(f32, f32, String)>),
    /// the sections' ways (right after `Pins`, key for key): held paused at the section's
    /// start rather than looped (`ESCT_Pause`), let go at once rather than at its next loop
    /// (`ESBM_BreakImmediately`), and how many times it loops by itself (`m_LoopCount`; 0: till
    /// its pin is pulled)
    PinModes(Vec<(bool, bool, u32)>),
    /// how far the player may look from where the scene faces him
    /// (`DisInterpTrackAllowPlayerLook`): from each time on, yaw and pitch least and most
    /// (degrees, yaw to the right, pitch up)
    Look(Vec<(f32, [f32; 4])>),
    /// what the scene asks of a character's AI (`InterpTrackAIControl`)
    AiControl(Vec<(f32, KAiKey)>),
    /// a material parameter (`InterpTrackFloatMaterialParam`, `..VectorMaterialParam`): the
    /// material instances' paths, its name, its curve (a float's in `v[0]`), whether a vector
    MatParam { materials: Vec<String>, param: String, points: Vec<KCurvePoint>, vector: bool },
    /// a colour or vector property (`InterpTrackColorProp`: a fog's `LightColor`;
    /// `InterpTrackVectorProp`: an actor's `DrawScale3D`)
    Color { prop: String, points: Vec<KCurvePoint> },
    /// a game parameter of the sound's (`InterpTrackAkRTPC`)
    Rtpc { name: String, points: Vec<KCurvePoint> },
}

/// A key of `InterpTrackAIControl`: what a character has in its right and left hands (its sword,
/// its pistol: drawn or put away), whether it stands as for a fight, and whom it aims or fires
/// at (a group's name, `Self`); none where the key leaves it be.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct KAiKey {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combat: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire: Option<String>,
}

/// A curve key (UE3 FInterpCurvePoint); floats use `v[0]`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default)]
pub struct KCurvePoint {
    pub t: f32,
    pub v: [f32; 3],
    pub arrive: [f32; 3],
    pub leave: [f32; 3],
    /// 0 linear, 1 curve, 2 constant
    pub mode: u8,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KDialog {
    /// index into `actors`
    pub actor: u32,
    /// index into `dialog_trees`
    pub tree: u32,
    /// a one-shot's speakers: the character speaking for it (`m_MeSpeaker.m_pAttachedActor`,
    /// its spawner's actor) and the others (`m_OtherSpeakers`)
    #[serde(default)]
    pub me: Option<u32>,
    /// (none for one with no character attached; a line's slot past the list is the player's,
    /// `m_PlayerAsSpeaker`)
    #[serde(default)]
    pub others: Vec<Option<u32>>,
}

/// A dialogue tree: its conversations, and the graph of hooks (Kismet inputs, the player
/// approaching or loitering...) and conditions (story flags, conversations already had,
/// branches) that picks one.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KDialogTree {
    /// object path (`Dlg_Havelock.DialogTree.Dlg_Havelock_HUB`)
    pub path: String,
    pub conversations: Vec<KConversation>,
    pub nodes: Vec<KDialogNode>,
}

/// A node of a dialogue tree's graph and its outputs (node indices, -1 unlinked).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct KDialogNode {
    pub kind: KDialogNodeKind,
    pub outs: Vec<i32>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum KDialogNodeKind {
    /// an entry (`DDH_KISMET_ACTIVATED` with its input names, one per output;
    /// `DDH_PLAYER_APPROACHES`, `DDH_PLAYER_LOITERS`...)
    Hook {
        hook: String,
        inputs: Vec<String>,
        /// what the hook watches for (the player's approach and loitering)
        #[serde(default)]
        poll: Option<KHookPoll>,
    },
    /// a conversation (index into the tree's)
    Conversation(u32),
    /// a story flag: output 1 when set, 0 when not
    StoryFlag(String),
    SetStoryFlag(String),
    /// a conversation (object path) already played: output 1, else 0
    Fired(String),
    /// at most once per this many seconds: output 0, else 1
    TimeLimit(f32),
    /// at random or in turn (output by `KBranch::Random`, `Sequential` or `Shuffled`)
    Branch(KBranch),
    /// activate a Kismet remote event
    Remote(String),
    /// anything else passes on through its first output
    Pass,
    /// the chaos level against this one (`DisConv_CompareDarknessLevel`): output 0 the same,
    /// 1 lower, 2 higher
    Darkness(i32),
    /// nothing here: the speaker's next tree is asked (`DisConv_TryFallbackTree`: a one-shot's
    /// words giving way to the character's own); a walk that ends any other way ends the search
    Fallback,
}

/// What a hook node watches for, polled as the player moves (`DisConv_Hook_*`).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum KHookPoll {
    /// the player coming within the close, medium or far distance of a speaker (m:
    /// `DisConv_Hook_Distance` `m_fCloseDistance`, `m_fMediumDistance`, `m_fFarDistance`; its
    /// outputs in that order)
    Distance([f32; 3]),
    /// the player staying within `radius` (m, on the ground plane) for `min`..`max` seconds
    /// (`DisConv_Hook_PlayerLoiter`)
    Loiter { radius: f32, min: f32, max: f32 },
    /// the player within `radius` (m, `m_fLookAtRadius`) of one of `targets` and looking at it
    /// for a while (`DisConv_Hook_PlayerLookAt` `m_LookAtTargets`: the actor's name, the angle
    /// off the view in degrees, seconds): that target's output
    LookAt { radius: f32, targets: Vec<(String, f32, f32)> },
    /// the player seen at one of these things (`DisConv_Hook_WitnessedInteraction`'s
    /// `m_AssociatedActors`, by name): that thing's output, else the one past them
    Witness(Vec<String>),
}

fn high_rank() -> u8 {
    3
}

/// A conversation flattened along its first links.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KConversation {
    pub label: String,
    pub steps: Vec<KDialogStep>,
    /// object path (for "conversation fired" conditions)
    #[serde(default)]
    pub path: String,
    /// plays once only (`m_bFireConvOnlyOnce`)
    #[serde(default)]
    pub once: bool,
    /// the steps its "Interrupted" and "Player Walked Away" ways start at (outputs 1 and 2)
    #[serde(default)]
    pub interrupted: Option<u32>,
    #[serde(default)]
    pub walked_away: Option<u32>,
    /// the player must be within this of the speaker (m, `m_bPlayerMustBeNear`,
    /// `m_fPlayerNearRadius`)
    #[serde(default)]
    pub near: Option<f32>,
    /// it holds the player (`m_bIsBlocking_Player`), its speakers (`m_bIsBlocking`) and
    /// lets them go when they notice something (`m_bStopBlockingForAINotice`)
    #[serde(default)]
    pub blocking_player: bool,
    #[serde(default)]
    pub blocking: bool,
    #[serde(default)]
    pub stop_for_notice: bool,
    /// a fight ends it though it doesn't hold its speakers (`m_bAlwaysInterruptForCombat`)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stop_for_combat: bool,
    /// it holds its speakers even from a fight or a search (`m_bCanStartDuringEnemyAwareness`)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub while_aware: bool,
    /// not while the player fights (`m_bNotWhenPlayerIsInCombat`)
    #[serde(default)]
    pub not_in_combat: bool,
    /// who it is had with (`DisConv_InitiatorSpeaker`): the one who set it off must speak this
    /// tree (object path, `m_pInitiatorDialogTree`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partner: Option<String>,
    /// the speakers it can't start with as they are: their slots, and when (1 fighting, 2 noticing
    /// or suspecting something, 4 in fear: `m_bNotWhileInCombat`, `..Suspicious`, `..Fearful`; 8 out
    /// of the tree's own speaker's sight, `m_bMustHaveLOS`)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub barred: Vec<(i32, u8)>,
    /// how it ranks (`m_Priority`: 1 low, 2 medium, 3 high, the class's, 4 not to be broken into):
    /// it takes a speaker only from one that ranks lower
    #[serde(default = "high_rank")]
    pub rank: u8,
    /// a one-shot's further speakers it can't be had without (their slots; `m_bOptional` ones aside)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<i32>,
    /// its lines quiet all others while it is had, however far they are said
    /// (`m_bMakeOtherDialogQuiet`)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiets: bool,
    /// Corvo keeps the body he carries while it holds him (`m_bAllowPlayerToCarryBody`)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub carries_body: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum KDialogStep {
    /// subtitle text and speaker slot
    Line(String, i32),
    /// the voice-over event of the following line (Wwise event name)
    Voice(String),
    /// play the matinee (`SeqAct_Interp` with this `m_MatineeGUID`)
    Matinee(String),
    /// activate a Kismet remote event
    Remote(String),
    /// set a story flag
    SetFlag(String),
    /// the player answers (`DisConv_PlayerChoice`): each option's text and the step its
    /// branch starts at (in this list)
    Choice(Vec<(String, u32)>),
    /// the chaos level against this one (`DisConv_CompareDarknessLevel`): the step the same,
    /// a lower and a higher level's branch starts at (none: the conversation ends)
    Darkness(i32, [Option<u32>; 3]),
    /// the end of a branch
    End,
    /// a branch within the conversation: the step each output's way starts at (none: the
    /// conversation ends)
    Branch(KBranch, Vec<Option<u32>>),
    /// the next line's voice radius (m, `m_fVoiceRadius`) and whether its subtitle is a main
    /// one (`m_bMainSubtitle`), when not the class's 30 m and main
    Reach(f32, bool),
    /// the end of a way that goes on as another conversation of the tree
    /// (`DisConv_ConversationRef`: that conversation's object path)
    Goto(String),
    /// the player's view turned to a speaker (`DisConv_PlayerLookAtSpeaker`: its slot) or a
    /// thing (`DisConv_PlayerLookAtActor`: where it stands, Bevy space) over `blend` seconds
    /// (`m_fBlendTime`), then, with `m_bUseLookConstraints`, held within `limits` (degrees of
    /// yaw and pitch, `m_fMaxYawDelta`, `m_fMaxPitchDelta`) of it, zoomed (`m_bUseZoom`) until it
    /// fills `zoom` % of the screen (`m_fZoomPercentOnScreen`), for `duration` seconds if set
    LookAt { speaker: Option<i32>, at: Option<[f32; 3]>, blend: f32, limits: Option<[f32; 2]>, zoom: Option<f32>, duration: Option<f32> },
    /// the view let go (`DisConv_PlayerStopLookAt`)
    StopLook,
    /// a node's `m_Label` passed (remembered by the speakers: `KBranch::Seen`)
    Label(String),
    /// the next line said to this speaker slot (`m_SpokenTo`; -1: nobody named), looking so
    /// (`m_LookType`, `eDisConvoLookType`: 0 as ever, 1 head and torso, 2 turning to face, 3 the
    /// head, 4 the eyes, 5 at nothing)
    To(i32, u8),
    /// a wait before what follows a line (`m_fBlurbEndDelay`, s)
    Pause(f32),
}

/// What a branch within a conversation goes by.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum KBranch {
    /// one of its outputs at random by their weights (`DisConv_RandomBranch`: `m_Branches`
    /// percentages), not the last one picked again where another is near as likely
    /// (`m_bTryKeepUnique`)
    Random { weights: Vec<f32>, unique: bool },
    /// its `count` outputs in turn, staying on the last unless looping
    /// (`DisConv_SequentialBranch`); counted for all who use its tree together, or for each
    /// (`m_bApplyGlobally`)
    Sequential { count: u32, looping: bool, global: bool },
    /// its `count` outputs in a shuffled turn, then output `count` ("Depleted") unless looping
    /// (`DisConv_RandomSequentialBranch`)
    Shuffled { count: u32, looping: bool, global: bool },
    /// a story flag (`DisConv_CheckStoryFlag`): output 1 set, 0 not
    StoryFlag(String),
    /// a conversation had (`DisConv_ConversationFired`, `DisConv_HadConversation`: object
    /// path): output 1 had, 0 not
    Fired(String),
    /// a task's state (`DisConv_CheckTaskState`: object path): outputs inactive, active,
    /// completed, failed
    TaskState(String),
    /// an objective completed (`DisConv_IsObjectiveComplete`), or had
    /// (`DisConv_HasObjective`): output 1 so, 0 not
    ObjectiveDone(String),
    HasObjective(String),
    /// the speaker's suspicion (`DisConv_CheckSpeakerSuspicionLevel`): output 0 none, 1 some
    Suspicion,
    /// who the speaker, or the one who set it off (`initiator`), is
    /// (`DisConv_SpeakerInStoryGroup`): the first of `groups` (story group names) it is in, else
    /// the last output
    StoryGroup { initiator: bool, groups: Vec<String> },
    /// the speaker, or the one who set it off, possessed (`DisConv_IsPossessed`): output 1 so,
    /// 0 not
    Possessed { initiator: bool },
    /// a label passed in a conversation (`DisConv_SeenDialogLabel`: the conversation's object
    /// path, `m_LabelToCheck`) remembered by the speaker, or by the player (`player`, his slots):
    /// output 1 so, 0 not
    Seen { player: bool, conv: String, label: String },
    /// Corvo holding a kind of thing (`DisConv_HasInventoryItemEquipped`: its class's name):
    /// output 1 so, 0 not
    Equipped(String),
    /// the speaker's, or the one who set it off's, pawn tweaks (`DisConv_SpeakerHasTweaks`:
    /// each entry's tweak by name and whether only it, `m_bExactMatch`, not one deriving from
    /// it): the first match's output, else the last
    Tweaks { initiator: bool, tweaks: Vec<(String, bool)> },
    /// the speaker there to speak (`DisConv_IsSpeakerAvailable`): output 1 so, 0 not
    Available,
    /// how the speaker stands to a fight (`DisConv_SpeakerCombatStatus`, `eDisConvCombatStatus`):
    /// 0 in combat (or down), 1 suspicious, 2 fearful, 3 otherwise
    CombatStatus,
    /// the player having a thing (`DisConv_HasInventoryItem`: its tweak's name and its class's,
    /// asked of the player's slot): output 1 so, 0 not
    HasItem { item: String, class: String },
    /// the speaker's, or the one who set it off's, faction (`DisConv_FactionBranch`: the
    /// factions' names): the first match's output, else the last
    Faction { initiator: bool, factions: Vec<String> },
    /// the speaker one of a spawner's (`DisConv_SpawnerBranch`: the spawners' names): the first
    /// match's output, else the last
    Spawner { initiator: bool, spawners: Vec<String> },
    /// how two speakers stand to each other (`DisConv_CheckSpeakerRelationship`: `m_iSpeaker`
    /// against `m_CompareSpeaker`, slots 0 the speaker, 1 the one who set it off, 2 the player;
    /// `EDisConvRelationship`): output 0 allies, 1 neutral, 2 enemies
    Relationship { a: i32, b: i32 },
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KObjective {
    pub path: String,
    pub text: String,
    pub tasks: Vec<KTask>,
    /// an optional objective (`m_bOptional`: its markers are `objectiveMarker_secondary`), one
    /// whose tasks get no markers (`m_bShowHUDMarkers` off)
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub no_markers: bool,
    /// one not completed by its tasks all being done (`m_bCompleteWhenAllTasksComplete` off:
    /// only by its scripts)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KTask {
    pub path: String,
    pub text: String,
    pub hidden: bool,
    /// the state it starts in when its objective is given (`m_InitialState`: `DTS_Inactive`,
    /// ...; none: the class's, `DTS_Active`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KOp {
    pub class: String,
    /// Object name, e.g. `SeqAct_Delay_3`.
    pub name: String,
    /// Enclosing `Sequence` op.
    pub parent: Option<u32>,
    pub inputs: Vec<KInput>,
    pub outputs: Vec<KOutput>,
    pub vars: Vec<KLink>,
    pub props: std::collections::BTreeMap<String, KVal>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KInput {
    pub desc: String,
    /// For sub-sequences: the inner `SequenceActivated` event this input fires.
    pub linked: Option<u32>,
    /// what activating it waits (`ActivateDelay`, s), and whether it takes nothing
    /// (`bDisabled`)
    #[serde(default)]
    pub delay: f32,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KOutput {
    pub desc: String,
    /// (op, input index, activation delay in seconds)
    pub links: Vec<(u32, u32, f32)>,
    /// For sub-sequences: the inner `FinishSequence` action that fires this output.
    pub linked: Option<u32>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KLink {
    pub desc: String,
    pub vars: Vec<u32>,
    /// Output variable link (written by the op).
    pub write: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KVar {
    pub class: String,
    /// `VarName`
    pub name: String,
    pub parent: Option<u32>,
    pub props: std::collections::BTreeMap<String, KVal>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum KVal {
    Bool(bool),
    Int(i32),
    Float(f32),
    Str(String),
    Vec3([f32; 3]),
    /// Index into `Kismet::actors`.
    Actor(u32),
    Op(u32),
    Var(u32),
    List(Vec<KVal>),
}

impl Kismet {
    /// The tweak of the pickup a `DisSeqAct_GivePickup` gives: its own, or, none, the one a
    /// variable links to it (what Griff drops in the Back Alley Brawl).
    pub fn given_pickup(&self, op: usize) -> Option<String> {
        let o = self.ops.get(op)?;
        let path = |v: Option<&KVal>| if let Some(KVal::Str(p)) = v { Some(p.clone()) } else { None };
        path(o.props.get("m_pPickup")).or_else(|| o.vars.iter().filter(|l| l.desc == "m_pPickup").flat_map(|l| &l.vars).find_map(|v| path(self.vars.get(*v as usize)?.props.get("ObjValue"))))
    }
}

/// A rat swarm spawner and its swarm's tweak (`DisTweaks_RatSwarm`: detection and escape
/// radii in UE units, rats needed to attack, bite damage, roaming radius...).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct RatSpawner {
    pub name: String,
    pub position: [f32; 3],
    /// rats it brings and how far around it (metres)
    pub count: u32,
    pub radius: f32,
    pub begin_play: bool,
    /// `Twk_RatsSpawner_Repopulate`, `_LargeRoam`, `_Scripted`
    pub tweak: String,
    pub params: std::collections::BTreeMap<String, f32>,
}

/// `Twk_RatSwarmGlobalManager`: its swarm (of `rat_spawners`), how far from Corvo the bodies it
/// comes for lie and it appears (m), and how long it takes to come (s), least and most each.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct CarrionRats {
    pub spawner: u32,
    pub corpse: [f32; 2],
    pub delay: [f32; 2],
    pub spawn: [f32; 2],
}

/// A trigger used with something carried (`DisTriggerAbstractItem`): the item it asks for
/// (`m_pRequiredItem`, its path) and how many (`m_Quantity`; none: a plain trigger), whether they are taken
/// (`m_bRemoveFromInventory`), whether it can be used from the start (`m_bEnabled`), its words
/// (its tweak's interactable: `m_Name`, `m_InteractText`) and the reach of its cylinder (m).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ItemTrigger {
    pub item: String,
    pub quantity: u32,
    pub remove: bool,
    pub enabled: bool,
    pub name: String,
    pub text: String,
    pub radius: f32,
}

/// A level actor referenced by the scripts and what it became in the scene.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KActor {
    pub name: String,
    pub class: String,
    pub position: [f32; 3],
    pub yaw: f32,
    pub instances: Vec<u32>,
    pub lights: Vec<u32>,
    pub spawner: Option<u32>,
    pub pickup: Option<u32>,
    pub volume: Option<u32>,
    pub start: Option<u32>,
    #[serde(default)]
    pub particles: Vec<u32>,
    #[serde(default)]
    pub sound: Option<u32>,
    /// index into `scene.rat_spawners`
    #[serde(default)]
    pub rat_spawner: Option<u32>,
    /// UE rotator (pitch, yaw, roll; 65536 per turn)
    #[serde(default)]
    pub rotation: [i32; 3],
    /// UE location (for matinee tracks, which work in UE space)
    #[serde(default)]
    pub ue_location: [f32; 3],
    /// camera actors: field of view (degrees)
    #[serde(default)]
    pub fov: f32,
    /// a usable object not to be used with a thing in hand (`m_bUsableWhileCarryingSomething`
    /// off: the ways out to other maps)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hands_free: bool,
    /// nor while possessing someone (`m_bUsableWhilePossessing` off: the ways out to other maps)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_host: bool,
    /// its `DrawScale3D`, where it has one: what a scene's own for it (`KTrack::Color`, a lift's
    /// ropes paid out) is measured against
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<[f32; 3]>,
    /// a fog actor: its layer (`scene.fog_layers`)
    #[serde(default)]
    pub fog: Option<u32>,
    /// a river krust (`scene.krusts`)
    #[serde(default)]
    pub krust: Option<u32>,
    /// a tripwire or a launcher (`scene.traps`)
    #[serde(default)]
    pub trap: Option<u32>,
    /// a physics burst (`RB_RadialImpulseActor`'s component): its reach (m), strength (UE
    /// units), whether it sets speeds outright (`bVelChange`) and fades with distance
    /// (`ImpulseFalloff` linear, else constant)
    #[serde(default)]
    pub impulse: Option<[f32; 4]>,
    /// a physics push along a line (`RB_LineImpulseActor`, the scripts' `SeqAct_Toggle`): its way
    /// (the actor's facing), its reach (`ImpulseRange`, m), its strength (`ImpulseStrength`, UE
    /// units), whether it sets speeds outright (`bVelChange`) and stops at the first thing it meets
    /// (`bStopAtFirstHit`)
    #[serde(default)]
    pub line_impulse: Option<[f32; 7]>,
    /// an animated usable object (`scene.usables`)
    #[serde(default)]
    pub usable: Option<u32>,
    /// a prop the matinees animate (a gangway lowering, a machine): its animated type
    /// (`scene.npc_types`, kind "device")
    #[serde(default)]
    pub device: Option<u32>,
    /// the clip it plays of itself, looping (its skeletal component's `Animations`: an
    /// `AnimNodeSequence` set `bPlaying`: a loom running, a clock's pendulum), its rate, and whether
    /// it loops
    #[serde(default)]
    pub ambient: Option<(String, f32, bool)>,
    /// its tweak and those it falls back on (`m_FallbackChainCooked`), as object paths: what
    /// `DisSeqCond_CompareTweaks` calls related (the Prison's sword is an
    /// `InventoryPickupSwordBase`)
    #[serde(default)]
    pub tweaks: Vec<String>,
    /// Granny Rags' wedding circle (`DisDLC07TriggerGrannyRecipe`): its radius and half height
    /// (m) and the characters that may stand for the groom and the bride
    /// (`m_pAllowedGroomTweaks`, `m_pAllowedBrideTweaks`: pawn tweak names)
    #[serde(default)]
    pub recipe: Option<(f32, f32, Vec<String>, Vec<String>)>,
    /// a trigger used with something carried (`DisTriggerAbstractItem`: Campbell's chair and
    /// the heretic's brand, Granny Rags' furnace and her cameo)
    #[serde(default)]
    pub item_trigger: Option<ItemTrigger>,
    /// the instances of actors attached to it (`Base`), which move with it: a gate's crusher
    #[serde(default)]
    pub riders: Vec<u32>,
    /// ... and the particle systems (`scene.particles`): a boat's wake
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fx_riders: Vec<u32>,
    /// a usable object that starts locked (its own `m_bLocked`: the Golden Cat's VIP door)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<ActorLock>,
    /// a usable object's words (its usable tweak's `m_pInteractableTweaks`): its name
    /// (`m_Name`, "Door to Brigmore Manor") and what using it does (`m_InteractText`, "`k Open")
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interact: Option<(String, String)>,
}

/// A usable object's lock: the keys that open it (`m_MatchingKeys`: "Golden Cat Master Key"),
/// and its tweak's sounds and words for it (`m_pUnlockSoundEvent`, `m_pUseWhileLockedSoundEvent`,
/// `m_LockedMessage`: "`k needed").
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct ActorLock {
    pub keys: Vec<String>,
    #[serde(default)]
    pub unlock_sound: String,
    #[serde(default)]
    pub locked_sound: String,
    #[serde(default)]
    pub message: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct AnimSetRef {
    /// AnimSet object path
    pub name: String,
    pub file: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct PropDef {
    pub name: String,
    pub mesh: u32,
    pub materials: Vec<u32>,
    /// a sword's blade, its ends in the mesh's frame (`BladeExtent_BL`, `BladeExtent_UR`: what
    /// its swings' trails span)
    #[serde(default)]
    pub blade: Option<[[f32; 3]; 2]>,
    /// a gun's muzzle in the mesh's frame (the pistol's `Spitfire`, `DisTweaks_FirePistol`'s
    /// `m_MuzzleSocketName`; the crossbow's `Ps_Muzzle_Socket`): its flash's place (x, y, z)
    /// and turn (a quaternion: x, y, z, w)
    #[serde(default)]
    pub muzzle: Option<[f32; 7]>,
    /// a saw's blade edge in the mesh's frame (`BladeEdge`: where its cut is reckoned from)
    #[serde(default)]
    pub edge: Option<[f32; 3]>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct SkeletonDef {
    pub name: String,
    pub bones: Vec<BoneDef>,
    /// The mesh's attachment sockets.
    #[serde(default)]
    pub sockets: Vec<SocketDef>,
}

/// What a clip's notifies mark, in seconds of the clip: the blade trailing (`DisNotify_Trails`:
/// from, so long), the blow's zone (`DishonoredNotify_AttackZone`: from, so long) and when the
/// attack may be broken off (`DishonoredNotify_AttackInterruptable`; 0 never), and when the
/// weapon falls from the hand (`DisNotify_DropItem`: the deaths', the finishers').
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ClipMarks {
    pub set: String,
    pub clip: String,
    pub trails: Vec<(f32, f32)>,
    pub zone: Option<(f32, f32)>,
    pub interruptible: f32,
    #[serde(default)]
    pub drops: Vec<f32>,
    /// when the body goes limp (`DishonoredNotify_Ragdoll`: near the deaths' ends, a wind
    /// blast's)
    #[serde(default)]
    pub ragdoll: Option<f32>,
    /// the feet placed on the ground from then on, or not (`DisNotify_FootPlacement`:
    /// `m_bEnableFootPlacement`; a kick's off as it starts, on as it ends: those at the
    /// clip's start and length)
    #[serde(default)]
    pub feet: Vec<(f32, bool)>,
    /// the lines the clip cues (`DishonoredNotify_FireDialogHook`: the dying's cry, the stealth
    /// kill's gasp, a taunt with its gesture), as the voices' dialog hooks
    #[serde(default)]
    pub hooks: Vec<(f32, String)>,
    /// every blow's zone (`DishonoredNotify_AttackZone`: start, length) and every shot it fires
    /// (`DishonoredNotify_FireProjectile`; a thug's fire breath, `DisNotify_WhiskeyFireDamage`),
    /// in order
    #[serde(default)]
    pub zones: Vec<(f32, f32)>,
    #[serde(default)]
    pub fires: Vec<f32>,
    /// the effects it starts (`AnimNotify_PlayParticleEffect`: a weeper's vomit as it coughs)
    #[serde(default)]
    pub fx: Vec<ClipFx>,
    /// when it starts its character's plague cloud (`DishonoredNotify_StartPlague`: a weeper's
    /// cough, and its retching on Corvo as it holds him)
    #[serde(default)]
    pub plague: Vec<f32>,
    /// when it turns its character's look off (`DisNotify_NPCDisableLookAt`: start, length, and
    /// how much, `m_LookAtFilter`: 0 the eyes, 1 the head, 2 the torso)
    #[serde(default)]
    pub look_off: Vec<(f32, f32, u8)>,
    /// when a foot comes down (`DishonoredNotify_Footfall`: Corvo's steps, cued by his arms'
    /// locomotion loops)
    #[serde(default)]
    pub footfalls: Vec<f32>,
    /// when its character's armour falls off (`DisNotify_DropArmor`: the beheadings', the fast
    /// deaths'): seconds in, its velocity in the character's frame (m/s: ahead, right, up), and
    /// which (0 all it wears, `eDisWhichArmorToDrop_All_Equipped`; 1 its head's, 2 its body's)
    #[serde(default)]
    pub armor: Vec<(f32, [f32; 3], u8)>,
    /// when its character's materials give way to another (`DisNotify_ReplaceMaterials`: the
    /// immolation's charred skin, the electrified death's vanishing): seconds in, the material's path
    #[serde(default)]
    pub recolor: Vec<(f32, String)>,
    /// its character's material parameters driven (`DisNotify_PawnMaterialParam`): seconds in,
    /// the parameter, its value and the seconds to reach it, then at the clip's end (its
    /// `m_EndScalarParameterInterpArray`) the value and seconds, if any
    #[serde(default)]
    pub mat_params: Vec<ClipMatParam>,
    /// when its character is open (`DisNotify_VulnerableRange`: from, to, and how: 0 killable, a
    /// blow a finisher; 1 off balance, a choke), its window `Duration` long and `m_fExtraTime` more
    /// where `m_bUseExtraTime`: the hit reactions', the panic's, a lost parry's, a hurt leg's, the
    /// rats' meal's, a lost blade lock's; a side step's off balance
    #[serde(default)]
    pub open: Vec<(f32, f32, u8)>,
    /// the view shaken near it (`DisNotify_CameraShake`: a tallboy's stomp): seconds in, the bone it
    /// comes from, how far it is felt (m) and its greatest jolt (uu/s)
    #[serde(default)]
    pub shakes: Vec<(f32, String, f32, f32)>,
    /// the noises it makes for the AI (`DisNotify_MakeAINoise`: a wolfhound's barks at Corvo):
    /// seconds in, its context (`EAINoiseContext`) and its loudness (`EAINoiseLoudness`)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub noises: Vec<(f32, String, String)>,
    /// while a block parries (`DisNotify_BlockParryZone`: Corvo's `Sword_Ready_ParryIdle_In`, 0.001 to
    /// 0.431 s): from, to
    #[serde(default)]
    pub parry_zone: Option<(f32, f32)>,
    /// while its character may turn as it plays (`DisNotify_NPCTurnControl`, the pawn's
    /// `m_bAnimAllowsTurnControl`): from, to
    #[serde(default)]
    pub turn_control: Vec<(f32, f32)>,
    /// a swing's chain: while a press is taken for the next (`DishonoredNotify_ChainInput`: from, to)
    /// and when that next begins (`DishonoredNotify_ChainExit`): Corvo's attacks
    #[serde(default)]
    pub chain_input: Option<(f32, f32)>,
    #[serde(default)]
    pub chain_exit: Option<f32>,
    /// when its player is free again as it plays on (`DisNotify_AnimStateUnlock`: an assassination's,
    /// a finisher's) and when its action is over (`DishonoredNotify_AnimStateExit`)
    #[serde(default)]
    pub unlock: Option<f32>,
    #[serde(default)]
    pub state_exit: Option<f32>,
    /// when its character's weapon moves (`DishonoredNotify_AttachEquippedItem`): seconds in, and to
    /// its hand (`ItemSocket_Equipped`) or not (its holster, `ItemSocket_Holstered`)
    #[serde(default)]
    pub attach: Vec<(f32, bool)>,
    /// when its player's held item shows or hides (`DishonoredNotify_ShowEquippedInvItem`,
    /// `m_bShow`: the sword put away as a choke takes hold, back as it lets go, out as it is drawn)
    #[serde(default)]
    pub show_item: Vec<(f32, bool)>,
    /// the wall of light's bolts' targets as it kills (`DisNotify_SetLightningTarget`): the corner a
    /// bolt comes from (`EDisBoltOrigin`: 0 top left, 1 top right, 2 bottom left, 3 bottom right) and
    /// the bone it strikes
    #[serde(default)]
    pub lightning: Vec<(u8, String)>,
    /// where the view is to be brought (`DishonoredNotify_CameraPitchTarget`: when, the camera
    /// bone's pitch as the clip starts, and its pitch then; degrees, up positive)
    #[serde(default)]
    pub pitch: Option<(f32, f32, f32)>,
    /// when a mantle gives its player back his control (`DishonoredNotify_AllowMantleEnd`)
    #[serde(default)]
    pub mantle_end: Option<f32>,
    /// when a body carried is let go of (`DishonoredNotify_ReleaseCorpse`: Corvo's drops)
    #[serde(default)]
    pub release_corpse: Option<f32>,
    /// when a character taken aback may act again (`DisNotify_EndSurprise`)
    #[serde(default)]
    pub end_surprise: Option<f32>,
    /// when a swimmer's stroke pushes (`DisNotify_SwimStroke`: Corvo's `Empty_Swim*`)
    #[serde(default)]
    pub strokes: Vec<f32>,
    /// the Heart's beats (`DisNotify_Heartbeat`): when, and which of its tweak's `m_Heartbeats`,
    /// each its sound and rumble
    #[serde(default)]
    pub heartbeats: Vec<(f32, u8)>,
}

/// A material parameter a clip drives on its character (`DisNotify_PawnMaterialParam`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ClipMatParam {
    pub time: f32,
    pub name: String,
    pub value: f32,
    pub interp: f32,
    pub end: Option<(f32, f32)>,
}

/// An effect a character's clip starts: seconds in, the particle system, the socket (or bone)
/// it plays at, and whether it is held there (`bAttach`) or left where it began.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ClipFx {
    pub time: f32,
    pub system: u32,
    pub socket: String,
    pub attach: bool,
}

/// A character's ragdoll (`PhysicsAsset`): its bodies on its bones, the joints between them.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct RagdollDef {
    pub name: String,
    pub bodies: Vec<RagBody>,
    pub joints: Vec<RagJoint>,
}

/// A ragdoll body (`RB_BodySetup`): its bone and its shapes in the bone's frame (Bevy space,
/// metres), its mass relative to its size (`MassScale`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct RagBody {
    pub bone: String,
    pub shapes: Vec<RagShape>,
    pub mass_scale: f32,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum RagShape {
    Sphere { at: [f32; 3], r: f32 },
    /// between the ends' centres
    Capsule { a: [f32; 3], b: [f32; 3], r: f32 },
    Box { at: [f32; 3], rot: [f32; 4], half: [f32; 3] },
    Hull { points: Vec<[f32; 3]> },
}

/// A ragdoll joint (`RB_ConstraintSetup`): a ball joint between a body (`ConstraintBone1`)
/// and the one it hangs from (`ConstraintBone2`), at a frame in each's bone (Bevy space: its
/// X the twist axis), its limits in degrees (`None` free).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct RagJoint {
    pub child: String,
    pub parent: String,
    pub child_frame: ([f32; 3], [f32; 4]),
    pub parent_frame: ([f32; 3], [f32; 4]),
    /// about the frame's Z (`Swing1LimitAngle`) and Y (`Swing2LimitAngle`)
    pub swing: Option<[f32; 2]>,
    pub twist: Option<f32>,
}

/// An attachment point relative to a bone (Bevy space).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct SocketDef {
    pub name: String,
    pub bone: String,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
}

/// Bind-pose bone, local to its parent, in Bevy space.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct BoneDef {
    pub name: String,
    pub parent: i32,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcType {
    /// Pawn tweak archetype path, e.g. "Pwn_EliteGuard_MTall_2.Pwn_EliteGuard_MTall_2".
    pub name: String,
    /// guard / overseer / thug / civilian / story / creature
    pub kind: String,
    pub skeleton: Option<u32>,
    pub body: Option<u32>,
    pub body_materials: Vec<u32>,
    pub head: Option<u32>,
    pub head_materials: Vec<u32>,
    /// Indices into `Scene::anim_sets`, in the pawn's AnimSets order.
    #[serde(default)]
    pub anim_sets: Vec<u32>,
    /// The voices this pawn may speak with (indices into `Scene::barks`).
    #[serde(default)]
    pub voices: Vec<u32>,
    /// Its faction (`Faction_Guard_Default`...) and whether that faction counts Corvo's
    /// among its enemies (`m_EnemyFactions`).
    #[serde(default)]
    pub faction: String,
    #[serde(default)]
    pub hostile: bool,
    /// Story group (`Twk_ID_CityGuard`): what the Heart says about them, script conditions.
    #[serde(default)]
    pub story_group: String,
    /// What Corvo becomes possessing one (`m_pPossessableTweaks`).
    #[serde(default)]
    pub possess: Option<Possessable>,
    /// the meshes' material slots (scene materials): what the scripts' new materials replace
    /// (`DisSeqAct_NPCSetMaterials` names slots)
    #[serde(default)]
    pub body_slots: Vec<u32>,
    #[serde(default)]
    pub head_slots: Vec<u32>,
    /// its face (`FaceFXAsset` of the head mesh): index into the map's `FaceFx::actors`
    #[serde(default)]
    pub facefx: Option<u32>,
    /// how it sees and notices (its vision and attention tweaks)
    #[serde(default)]
    pub sight: Option<Sight>,
    /// what it can take and deal (its attributes and arms)
    #[serde(default)]
    pub stats: Option<NpcStats>,
    /// what it carries on its sockets (a tallboy's tanks)
    #[serde(default)]
    pub attachments: Vec<NpcAttachment>,
    /// it goes on through bent time (`DisTweaks_Pawn.m_bAlwaysOutOfBendTime`: the trials'
    /// Daud, whose duel stops the world)
    #[serde(default)]
    pub out_of_bend: bool,
    /// a target whose death slows the world (`DisTweaks_NPCPawn.m_bIsDramaticAssassinationTarget`:
    /// Campbell, Martin, the trials' marks)
    #[serde(default)]
    pub dramatic: bool,
    /// its ragdoll (`m_pPhysicsAsset`), in `Scene::ragdolls`
    #[serde(default)]
    pub ragdoll: Option<u32>,
    /// its pawn tweak and those it falls back on (`m_FallbackChainCooked`), by object name:
    /// what the chaos deeds' victims are told by (`Pwn_Civ_Base`, `Pwn_Guard_Base`...)
    #[serde(default)]
    pub lineage: Vec<String>,
    /// the heads it may have (`m_RandomHeadMeshes`), as types alike but for the head: each and
    /// its chance, this type first; empty: just this one
    #[serde(default)]
    pub variants: Vec<(u32, f32)>,
    /// per material slot of its head and of its body, the materials it may wear instead
    /// (`m_MaterialVariation`, `m_BodyVariationMaterials`): each and its chance, not
    /// normalized (the first whose running sum passes the roll; none: the slot's own)
    #[serde(default)]
    pub head_variation: Vec<Vec<(u32, f32)>>,
    #[serde(default)]
    pub body_variation: Vec<Vec<(u32, f32)>>,
    /// the pool its body bleeds (`m_pBodyTweaks`' `m_BloodDecal`)
    #[serde(default)]
    pub blood_pool: Option<Decal>,
    /// what the story can't go on without (`m_pPlotSettingsTweak`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot: Option<PlotSettings>,
}

/// A character's part in the story (`DisTweaks_NPCPlotSettings`): what ends the game, after how
/// long (s) and with which words: it turning on Corvo, its death, Corvo in its body; the damage
/// that does so of itself (classes: `DisDamageType_Arrow_Sleep`); whether its body is left lying.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct PlotSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostile: Option<(f32, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dead: Option<(f32, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub possessed: Option<(f32, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub damage: Vec<String>,
    #[serde(default)]
    pub keep_body: bool,
}

/// A decal (a `DishonoredDecalInfo`): the materials it's drawn with (one at random), the bones
/// it may spread under (a body's pool), its least and most size (uu), and its growth: a step
/// each time step (uu, s) when it stretches (`DCL_STRETCH`; else its most size at once); the
/// least speed of a contact it marks (uu/s); done, it goes once unseen for its lifetime (s).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Decal {
    pub materials: Vec<u32>,
    pub bones: Vec<String>,
    pub min: [f32; 2],
    pub max: [f32; 2],
    pub step: [f32; 2],
    pub time_step: f32,
    pub stretch: bool,
    pub lifetime: f32,
    #[serde(default)]
    pub min_velocity: f32,
}

/// A character's numbers and arms. Its attributes are those of its pawn's attribute tweak
/// (`m_pAttributeTweaks[1]`: of the four slots only the Normal one is authored, its
/// `DisAttribute`s holding the four difficulties), by name without `m_` (`HealthMax`,
/// `ParryChanceOfStarting`...): easy, normal, hard, very hard.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcStats {
    pub attributes: std::collections::BTreeMap<String, [f32; 4]>,
    /// what it carries (`m_ContentInventoryLoadout`)
    pub weapons: Vec<NpcWeapon>,
    /// its ammunition (`m_Ammo`): type (`Bullet`, `Arrow`, `Grenade`...) and count
    pub ammo: Vec<(String, i32)>,
    /// the crosshair's line over it asleep (`m_AsleepCrosshairText`: "(Unconscious)")
    pub asleep_text: String,
    /// its snoring out cold, started and stopped (`m_pStartSnoringEvent`, `m_pStopSnoringEvent`)
    #[serde(default)]
    pub snoring: [String; 2],
    /// its combat tweak: the damage of a hit it reacts to and of a big one
    /// (`m_HitReact_Min_Damage`, `m_HitReact_High_Damage`), and what a rat swarm eating it does
    /// a second (`m_fRatSwarmDamagePerSecond`)
    pub hit_react: [f32; 2],
    pub rat_dps: f32,
    /// the ways it throws grenades (an overseer's)
    #[serde(default)]
    pub grenades: Vec<GrenadeThrow>,
    /// its blade's moves
    #[serde(default)]
    pub melee: Vec<MeleeMove>,
    /// the attack patterns its combat behaviour draws one of (`m_AttackPatterns`, a pattern
    /// listed again weighing more): what each says of its blade's moves
    #[serde(default)]
    pub attack_patterns: Vec<Vec<PatternOverride>>,
    /// and those it draws one of while it waits outside the ring of those at Corvo
    /// (`m_OuterSkirmishAttackPatterns`)
    #[serde(default)]
    pub outer_patterns: Vec<Vec<PatternOverride>>,
    /// where each of those outer patterns places it about Corvo
    #[serde(default)]
    pub outer_shapes: Vec<PatternShape>,
    /// what it throws at Corvo with its bare hand (its move `Throw` among the blade's)
    #[serde(default)]
    pub throwing: Option<NpcThrowing>,
    /// a thug's whiskey bottle: its fire breath and the bottle it throws (its moves
    /// `WhiskeyFire` and `ThrowWhiskey` among the blade's)
    #[serde(default)]
    pub whiskey: Option<NpcWhiskey>,
    /// a music box's tunes (`DisTweaks_WepMusicBox`'s `DisTweaks_NPCTune_Combat` and
    /// `DisTweaks_NPCTune_Protection`)
    #[serde(default)]
    pub tunes: Option<NpcTunes>,
    /// a witch's hand (`DisDLC06Tweaks_WepWitchHand`): her scream, her vanishing and her
    /// tentacles (The Brigmore Witches)
    #[serde(default)]
    pub witch: Option<NpcWitch>,
    /// a whaler's Attract Spell (`DisTweaks_NPCAttractSpell`): the grade over Corvo's view while
    /// it pulls him
    #[serde(default)]
    pub attract: Option<NpcAttract>,
    /// a grave hound's bones (`DisDLC07Tweaks_Gravehound`): its skull, and its coming back
    #[serde(default)]
    pub gravehound: Option<NpcGravehound>,
    /// how its firearm or bow shoots (its `DisTweaks_NPCFireGun` / `DisTweaks_NPCFireBow`)
    #[serde(default)]
    pub fire: Option<FireContext>,
    /// when it taunts Corvo (its weapon's `DisTweaks_NPCTaunt`: reach, angle, cooldowns)
    #[serde(default)]
    pub taunt: Option<FireContext>,
    /// the plague it carries (a weeper's)
    #[serde(default)]
    pub plague: Option<NpcPlague>,
    /// how it paces its fight (its combat behaviour's `DisTweaks_AISubProcess_ManageAttacks`)
    #[serde(default)]
    pub pacing: Option<NpcPacing>,
    /// its glances at someone it has noticed, by behaviour (`Idle`, `Guard`, `Patrol`, `Search`...)
    #[serde(default)]
    pub gaze: std::collections::BTreeMap<String, NpcGaze>,
    /// how danger zones steer it, and the one its aim lays
    #[serde(default)]
    pub danger: NpcDanger,
    /// its brain holds scenes above all else (`TweaksBehavior_Soiree_Comply`, `EAISlot_Comply`)
    #[serde(default)]
    pub scene_comply: bool,
    /// how its locomotion turns and speeds up
    #[serde(default)]
    pub loco: NpcLoco,
    /// a whale butcher's saw (`DisDLC06Tweaks_WepSaw`): its running blade and its spray
    #[serde(default)]
    pub saw: Option<NpcSaw>,
    /// a hound master's whistle for the wolfhounds (`DisTweaks_AIBehavior_SummonWolfhound`)
    #[serde(default)]
    pub summon: Option<NpcSummon>,
    /// whether it can be left open to a finisher (killable) and thrown off balance (choked in a
    /// fight), `DisDLC06Tweaks_VulnerabilityEx.m_VulnerabilitySetup[eDisVulnerabilityType]` (its
    /// `m_pDLC06SharedTweaks`' `m_pVulnerabilityExTweaks`: a saw butcher, Daud's Corvo neither)
    #[serde(default)]
    pub vulnerable: Option<[bool; 2]>,
    /// what a fight with it adds to the music's intensity (`m_CombatIntensityType`,
    /// `EDisCombatMusicIntensityObjectType`: 0 none, 1 rat, 2 wolfhound, 3 thug, 4 guard, 5 elite
    /// guard, 6 tallboy, 7 weeper; the music tweak's `m_fCombatIntensityContribution` by it). None
    /// for maps cooked before it was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<u8>,
    /// how it answers Corvo's acts (its brain's `m_pReactionTweaks`: `m_Response_<name>`)
    #[serde(default)]
    pub responses: Vec<NpcResponse>,
    /// its body drawn in by Daud's Pull (The Brigmore Witches' pawns, `DisDLC07Tweaks_NPCPawn`)
    #[serde(default)]
    pub pull: Option<NpcPull>,
    /// its own Pull on its foes (Daud's assassins in The Brigmore Witches, `DisDLC07Tweaks_NPCPullSpell`)
    #[serde(default)]
    pub pull_spell: Option<NpcPullSpell>,
}

/// An assassin's Pull on its foe (`DisDLC07Tweaks_NPCPullSpell`): from `range` (m) away within
/// `angle` (degrees) in sight, its foe is drawn at `speed` (m/s) to `stop` before it, held up
/// `lift` (m) off the floor once within `lift_distance`, and struck down after `coup` seconds held
/// (`m_fLiftTimeBeforeCoupDeGrace`: `DisDLC07Tweaks_NPCPullSpellCoupDeGrace`). Only with Daud's Arcane
/// Bond and Pull at `bond` and `leader` (`m_RequiredArcaneBondLevel`, `_LeaderPullPowerLevel`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcPullSpell {
    pub range: [f32; 2],
    pub angle: f32,
    pub speed: f32,
    pub stop: f32,
    pub lift: [f32; 2],
    pub lift_distance: f32,
    pub coup: f32,
    pub bond: u8,
    pub leader: u8,
    /// a witch's time before she blinks out of it (`m_TeleportDelay`)
    #[serde(default)]
    pub teleport: [f32; 2],
}

/// A body drawn in by Pull (`DisDLC07Tweaks_NPCPawn`): the force on its bone toward Daud
/// (`m_fPullForce`, m/s²), the bone it is drawn by (`m_PullBoneName`: the neck, a Dead Eel's
/// spine), and the lift that holds it up by how far it lies above or below him
/// (`m_PullUpForce`, `DeadPullUpForceSettings`: its `m_Min`, `m_Medium`, `m_Max` thresholds,
/// each (height m, lift m/s²)).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcPull {
    pub force: f32,
    pub bone: String,
    pub up: [[f32; 2]; 3],
}

/// A character's answer to an act of Corvo's (`TweakAIResponse`): of `name` (`HurtByPlayerAlly`,
/// `HurtByPlayerNeutral`, `WitnessPickpocket`...), whether it answers at all; the warnings it
/// gives first (`m_iNumWarningsBeforeReaction`, their `warn_hook` line), forgotten `duration` s
/// after the last when they `expire`; the act's least weight (`m_fResponseThreshold`); then its
/// answer, its line (`hook`) and whether it turns on him (`m_eCategory` Hostile, else Harmless).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcResponse {
    pub name: String,
    pub enabled: bool,
    pub warnings: u32,
    pub expire: bool,
    pub duration: f32,
    pub threshold: f32,
    pub warn_hook: String,
    pub hook: String,
    pub hostile: bool,
}

/// A hound master's whistle (`DisTweaks_AIBehavior_SummonWolfhound` among its brain's behaviours):
/// fighting, it calls up to `max` wolfhounds (`m_iMaxHoundsToSummon`), of its own squad only if
/// `squad` (`m_bSquadTagMustMatch`), again after `interval` s (`m_fSummonInterval`), its whistle
/// (`m_SFX_Whistle`) heard as far as its `loudness` (`m_SummonLoudness`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcSummon {
    pub max: u32,
    pub squad: bool,
    pub interval: f32,
    pub whistle: String,
    pub loudness: String,
}

/// A whale butcher's saw (`DisDLC06Tweaks_WepSaw`, its NPC contexts):
/// - its running blade (`DisDLC06Tweaks_NPCSawCut`, "Continuous Blade"): damage a second by
///   difficulty (`m_SawDamagePerSecond`) to what is within `radius` (m) of the blade's edge and
///   `angle` (degrees) of the butcher's facing, from a front `width` (m) wide, at most `rate`
///   times a second;
/// - its spray of shrapnel (`DisDLC06Tweaks_NPCFireSaw`, `DLC06_Proj_SawProjectile`): a shot each
///   `delay` s (min, max) for `duration` s at most, at `speed` m/s, `spread` m wide at its mark;
/// - the danger it lays while it sprays (`DisDLC06Tweaks_AIBehavior_ButcherCombat`:
///   `m_fSawDangerCapsuleLength`, `_Radius`, m).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcSaw {
    pub cut_dps: [f32; 4],
    pub radius: f32,
    pub angle: f32,
    pub width: f32,
    pub rate: f32,
    pub delay: [f32; 2],
    pub duration: f32,
    pub speed: f32,
    pub spread: f32,
    pub danger: [f32; 2],
}

/// How a character's locomotion turns and speeds up (its pawn tweak's
/// `m_pComponentLocomotionConfig`, an `ArkComponentLocomotionConfig`; unset, the class
/// default's `DefaultLocomotionConfig`): each speed mode's top turn rate by name
/// (`m_fRotationMaxSpeed`, degrees a second), each modifier's acceleration and deceleration
/// (m/s²) and speed multiplier by name, and the turn's own: its rate's multiplier with a wall
/// ahead and with one only beside it (`m_fRotationSpeedMultiplier`,
/// `m_fEmergencyRotationSpeedMultiplier`), its acceleration's over its rate
/// (`m_fRotationAccelMultiplier`), and the turn past which it looks for walls and how far ahead
/// and aside (`m_fMinAngleToTestWalls` degrees, `m_fTestWallsFrontDist`,
/// `m_fTestWallsLateralDist` m).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct NpcLoco {
    pub modes: Vec<(String, f32)>,
    pub modifiers: Vec<(String, f32, f32, f32)>,
    pub wall_mult: f32,
    pub side_mult: f32,
    pub accel_mult: f32,
    pub wall_angle: f32,
    pub wall_front: f32,
    pub wall_side: f32,
}

/// How the AI's danger zones steer a character (its brain's `m_pSteeringTweaks`:
/// `m_DangerSteeringSettings` `{m_bTickAllowed, m_fInfluenceSmoothSpeed}` and
/// `m_fInfluenceFadeSpeed`, a second each), and the zone its aim lays about its target (a
/// tallboy's combat behaviour, `m_fAimingDangerSphereRadius`, m; 0: none). And how its paths
/// take running walls of light (its brain's `m_eWallsOfLightConfidence`: 0 heedless, 1 fearing
/// them, 2 confident through its friends' walls it hasn't seen kill).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct NpcDanger {
    pub steered: bool,
    pub smooth: f32,
    pub fade: f32,
    pub aim_radius: f32,
    #[serde(default)]
    pub walls: u8,
}

impl Default for NpcDanger {
    fn default() -> Self {
        NpcDanger { steered: true, smooth: 2.0, fade: 2.0, aim_radius: 0.0, walls: 0 }
    }
}

/// A behaviour's passing glances (`DisTweaks_AISubProcess_FleetingGaze`): how near (m) and how far
/// off its facing (degrees) what it looks at may be (`m_fGazeRadius`, `m_fGazeAngleDegrees`), the
/// time between two and how long one lasts (s: `m_GazeInterval`, `m_GazeDuration`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct NpcGaze {
    pub radius: f32,
    pub angle: f32,
    pub interval: [f32; 2],
    pub duration: [f32; 2],
}

/// A fighter's pacing (`DisTweaks_AISubProcess_ManageAttacks`, at normal difficulty): blows a
/// flurry (`m_AttacksPerFlurry`) and the rest after (`m_StaminaRecoveryDuration`, s); Corvo's
/// blows that threaten it (within `m_fAngleOfPerceivedMeleeThreat` degrees of his facing) and
/// how many before it steps back (`m_IncomingAttacksBeforeBackStep`), forgotten after
/// `m_fTimeToForgiveIncomingAttacks` s; his firearm or bow aimed at it (within
/// `m_fAngleOfPerceivedRangedThreat` degrees) and how long before it steps aside
/// (`m_TimeForThreatToCauseSideStep`, s); its aggression: lost per damage, regained a second,
/// and its moves' cooldowns at none (`m_fAggressionDeltaPerDamage`, `m_fAggressionRegenRate`,
/// `m_fCooldownFactorAtMinAggression`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcPacing {
    pub flurry: [f32; 2],
    pub stamina: [f32; 2],
    pub melee_threat: f32,
    pub back_step_after: [f32; 2],
    pub forgive: f32,
    pub ranged_threat: f32,
    pub side_step_after: [f32; 2],
    pub aggression: [f32; 3],
    /// the danger zone it lays along its line of fire to Corvo while that line is clear (its
    /// `m_bManageProjectileDanger`, `m_SecondaryUsageInfo`'s `m_AllyCheckDimensions`: the
    /// sweep's half width and height, m), and whether that line starts at its head (else its
    /// left arm: `m_AttackOrigin`)
    #[serde(default)]
    pub line_of_fire: Option<[f32; 2]>,
    #[serde(default)]
    pub fire_from_head: bool,
    /// how long after its warning (`COMBAT_THREAT_OFFSCREEN`) it may strike Corvo from out of his
    /// view (its combat barks' `m_TimeBetweenWarningAndOffscreenAttack`, s: the city guards' 1-2;
    /// none, no wait)
    #[serde(default)]
    pub offscreen_warning: Option<[f32; 2]>,
}

/// A plague carrier's (a weeper's pawn: `m_bHasPlague`). The cloud its cough starts deals
/// `m_iPlagueDmgPerTick` every `m_fPlagueDmgePeriod` s for `m_fPlagueDmgLength` s (a range) to
/// those within `m_fPlagueRadius` (m) and `m_fPlagueDmgAngle` degrees of its facing. Flies hang
/// about it (`m_pPlagueVFX` at `m_PlagueFXSocket`, gone `m_PlagueDeathFadeTimer` s after it dies)
/// with their buzz (`m_PlagueSFX_Idle_Start` / `_Stop`, heard within `m_PlagueSFX_MaxDistance`
/// m). The cloud striking shows its lens effect
/// (`m_pPlagueLensFXClass`'s `PS_CameraEffect`) and sound (`m_PlagueSFX_Damage`). Its weep
/// behaviour coughs every `m_fCoughingCooldown` s (a range).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcPlague {
    pub per_tick: f32,
    pub period: f32,
    pub length: [f32; 2],
    pub radius: f32,
    pub angle: f32,
    pub flies: Option<u32>,
    pub socket: String,
    pub fade: f32,
    pub buzz: [String; 2],
    pub buzz_reach: f32,
    pub lens: Option<u32>,
    pub hurt: String,
    pub cough: [f32; 2],
}

/// A firearm's or bow's shooting context (`DisTweaks_NPCFireGun`, `DisTweaks_NPCFireBow`): its
/// reach (`m_fMinContextRange`, `m_fMaxContextRange`, `m_fIdealContextRange`, m), the angle
/// off its facing it shoots within (`m_fAllowedAngle`, degrees), and its cooldowns
/// (`m_ContextCooldown`, `m_ContextCooldownWhenUnreachable`, s).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct FireContext {
    pub range: [f32; 3],
    pub angle: f32,
    pub cooldown: [f32; 2],
    pub cooldown_unreachable: [f32; 2],
    /// a bow's: how fast its bolt flies (`m_fProjectileSpeed`, m/s) and how far a miss turns
    /// aside at most (`m_fCheatAngleDeviation`, degrees)
    #[serde(default)]
    pub speed: f32,
    #[serde(default)]
    pub miss_angle: f32,
    /// a taunt's: broken off once its conditions fail (`m_bAbortIfConditionsInvalidate`)
    #[serde(default)]
    pub abort: Option<TauntAbort>,
}

/// When a taunt is broken off (its check 0x00C27B70): once it has gone on `after` s
/// (`m_fAbortMinCommitTime`), Corvo out of its `range` (m, `m_AbortContextRange`), more than
/// `height` m above or below (`m_fAbortMaxContextHeightDifference`, none if negative), or out of
/// its `angle` (degrees, `m_fAbortAllowedAngle`), or a danger zone pushing it.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct TauntAbort {
    pub after: f32,
    pub range: [f32; 2],
    pub height: f32,
    pub angle: f32,
}

/// One of a character's blade moves (its weapon's NPC contexts: `DisTweaks_NPCAttackShort`,
/// `..Medium`, `..Long`, `DisTweaks_NPCBash`): its reach, the angle off its facing it needs,
/// its cooldown, how far ahead it leads its target (`m_fPredictionTime`: a lunge), its chance
/// of a big hit.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct MeleeMove {
    /// `Short`, `StepBack` (a blow stepping back from someone too close), `Medium`, `Long`,
    /// `Bash`, `Jump` (a charge), a thug's `WhiskeyFire` and `ThrowWhiskey` (its bottle's,
    /// `NpcWhiskey`), `Throw` (its bare hand's, `NpcThrowing`), the turning blows at someone to
    /// its side or behind (`Left90`, `Right90`, `Left180`, `Right180`: `angle` about that
    /// side); or a dodge, `SideStep`, `BackStep`; a counter after its parry, `Riposte`; a shove
    /// at someone in its way, `Push`; lying in wait round a corner, `Ambush`
    pub kind: String,
    /// metres: least, most, ideal; and the most height between them (`m_fMaxContextHeightDifference`)
    pub range: [f32; 3],
    pub height: f32,
    /// degrees (`m_fAllowedAngle`)
    pub angle: f32,
    pub cooldown: [f32; 2],
    pub lead: f32,
    pub big: f32,
    /// a dodge's step (m: `m_fSideStepDistance`, `m_fBackStepDistance`)
    #[serde(default)]
    pub step: f32,
}

/// A thug's whiskey bottle (`DisTweaks_WepWhiskeyBottle`, on its `HolsterBottle` socket, drawn
/// into `LeftHandWpn`). Its fire breath (`DisTweaks_NPCWhiskeyFire`): a swig spat through a flame
/// from `m_DamageSocket`, as far as `m_fDamageRange` (m) within `m_fDamageRadius` (m) of its
/// line, dealing `m_fDamage` and blinding Corvo for `m_fBlindEffectTime` (s). The bottle it
/// throws (`DisTweaks_NPCThrowWhiskey`): at `m_fThrowSpeed` (m/s), sooner again with Corvo out
/// of reach (`m_ContextCooldownWhenUnreachable`), bursting where it lands
/// (`DisTweaks_WhiskeyBottle.m_pExplosionTweaks`). (Their effects are the scene's, by name:
/// `whiskey_smoke`, `whiskey_trail`, `whiskey_burst`.)
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcWhiskey {
    pub socket: String,
    pub fire_range: f32,
    pub fire_radius: f32,
    pub fire_damage: f32,
    pub blind: f32,
    pub throw_speed: f32,
    pub cooldown_unreachable: [f32; 2],
    pub blast: TrapBlast,
}

/// A character's throwing hand (`DisTweaks_WepThrowingHand`'s `DisTweaks_NPCThrow`): one of the
/// throwables (`Twk_Thrown_CommonExterior`, `thrown_0..2` in the scene's props) thrown at Corvo
/// at `m_fThrowSpeed` (m/s), sooner again with him out of reach
/// (`m_ContextCooldownWhenUnreachable`), harming him by the hand's ranged damage (by
/// difficulty).
/// A witch's hand's contexts (`DisDLC06Tweaks_WepWitchHand`'s NPC slots), distances in metres:
/// - her scream (`DisDLC06Tweaks_NPCWitchScream`): Corvo within `ctx_range` (and `height`) and
///   `angle` of her front, it strikes along her line as far as `range`, within `radius` of it,
///   for `damage` by difficulty; again after `cooldown`;
/// - her vanishing (`DisDLC06Tweaks_NPCWitchTeleport`): gone for `delay` and back where Corvo
///   is in sight, `from_player` away from him within `player_angle` of her bearing from him and
///   `reach` from where she was; at him within `ctx_range`, again after `cooldown`;
/// - her tentacles (`DisDLC07Tweaks_NPCSummonTentacle`): one called up within `near_target`
///   of Corvo, him within `ctx_range` and `angle`; again after `cooldown`;
/// - her magic (`DisTweaks_NPCFireBow`, `DLC07_Proj_WitchMagic`): its speed (m/s) and drop.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcWitch {
    pub scream_ctx_range: f32,
    pub scream_height: f32,
    pub scream_angle: f32,
    pub scream_range: f32,
    pub scream_radius: f32,
    pub scream_damage: [f32; 4],
    pub scream_cooldown: [f32; 2],
    pub teleport_ctx_range: f32,
    pub teleport_reach: [f32; 2],
    pub teleport_from_player: [f32; 2],
    pub teleport_player_angle: f32,
    pub teleport_delay: [f32; 2],
    pub teleport_cooldown: [f32; 2],
    pub summon_ctx_range: f32,
    pub summon_angle: f32,
    pub summon_near_target: f32,
    pub summon_cooldown: [f32; 2],
    pub magic_speed: f32,
    pub magic_gravity: f32,
}

/// A grave hound (`DisDLC07Tweaks_Gravehound`), distances in metres: dead, it falls apart
/// (`m_fFadeOutDuration`) and leaves its skull (`m_pSkull`: `prop`, `m_Health`) after
/// `skull_delay`; while the skull lasts it comes back after `respawn` seconds, within
/// `respawn_reach` of the skull and not within `avoid_player` of Corvo, fading in
/// (`m_fFadeInDuration`). A skull it starts as (its spawner's `m_bStartAsSkull`) gets up once
/// disturbed, after `disturbed` seconds.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcGravehound {
    pub respawn: [f32; 2],
    pub disturbed: [f32; 2],
    pub skull_delay: f32,
    pub respawn_reach: f32,
    pub avoid_player: f32,
    pub fade_out: f32,
    pub fade_in: f32,
    pub prop: String,
    pub skull_health: f32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcThrowing {
    pub speed: f32,
    pub cooldown_unreachable: [f32; 2],
    pub damage: [f32; 4],
}

/// What an AI attack pattern says of one of its character's blade moves
/// (`DisTweaks_AIAttackPattern.m_ItemContextOverrides`): the move (as `MeleeMove::kind`), whether
/// it may be used (`m_bContextEnabled`) and how soon again (s: `m_ContextCooldown`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct PatternOverride {
    pub kind: String,
    pub enabled: bool,
    pub cooldown: [f32; 2],
}

/// Where an attack pattern places its character about Corvo: at the ideal reach of one of its
/// moves (`m_pIdealRangeSource`: a move's kind, or `Projectile` for its firearm's or throw's),
/// off to its flank (`m_fFlankAngleDegrees`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct PatternShape {
    pub ideal: String,
    pub flank: f32,
}

/// A whaler's Attract Spell: its grade over Corvo's view as it pulls him (`m_AttractPpOverride`'s
/// `m_UberPpParameters` flattened, its lineage's levels over the class's) and the speed it blends
/// in and out at (`m_fAttractPpOverrideBlendSpeed`, a second).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcAttract {
    pub post: std::collections::BTreeMap<String, f32>,
    pub blend_speed: f32,
}

/// A musical Overseer's tunes.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcTunes {
    /// the hurting tune (`DisTweaks_NPCTune_Combat`): reach (m) and allowed angle (degrees),
    /// the damage each `m_fMusicEffectPeriod` (s), the push away (`m_fMusicEffectRepulseForce`,
    /// m/s) and its start / stop sounds; it stops after Corvo is out of reach / unseen (s)
    pub combat_range: f32,
    pub combat_angle: f32,
    pub damage: f32,
    pub period: f32,
    pub repulse: f32,
    /// the push away while it hurts (`m_fRepulseForceRange`, m/s a second): the least at its reach,
    /// the most up close
    #[serde(default)]
    pub repulse_range: [f32; 2],
    pub damage_sounds: [String; 2],
    pub stop_out_of_range: f32,
    pub stop_unseen: f32,
    /// the protective tune (`DisTweaks_NPCTune_Protection`'s `DisTweaks_Tune_Protection`):
    /// disorient and inhibit radii (m), and the sounds as Corvo crosses them (disorient start,
    /// stop, inhibit start, stop)
    pub disorient: f32,
    pub inhibit: f32,
    pub protect_sounds: [String; 4],
}

/// A way a character throws grenades: a context of its grenade weapon
/// (`DisTweaks_NPCLobGrenadeAtUnreachable`, `DisTweaks_NPC_OverseerJumpAway`,
/// `DisTweaks_NPCAttackUnder_Grenade`, `DisTweaks_NPCThrowGrenade`), and its grenade.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct GrenadeThrow {
    /// the context's class
    pub kind: String,
    /// its reach (m): least, most, ideal; the least while Corvo is out of reach
    /// (`m_fMinContextRange`..., `m_fMinContextRangeWhenUnreachable`)
    pub range: [f32; 3],
    pub range_unreachable: f32,
    /// seconds between throws (`m_ContextCooldown`), and while Corvo is out of reach
    pub cooldown: [f32; 2],
    pub cooldown_unreachable: [f32; 2],
    /// the throw's speed (m/s), the clearance of a jump away (m)
    pub speed: f32,
    pub jump: f32,
    /// its grenade (`DisTweaks_GrenadeComponent`): the fuse and the most left once it hits
    /// someone (`m_fDetonationDelay`, `m_fMinDetonationDelayAfterHit`)
    pub fuse: [f32; 2],
    pub blast: TrapBlast,
    /// the danger zone its throw lays from the thrower to its target (`m_fGrenadeDangerZone`, m)
    #[serde(default)]
    pub danger: f32,
    /// its grenade's look in flight, and a blast that lingers
    #[serde(default)]
    pub look: GrenadeLook,
}

/// A character's grenade as it flies and goes off (its projectile: `m_pGrenadeTweaks`,
/// `m_pTrailEffect`): its mesh (the prop `wep:<path>`, `m_pSkeletalMesh`) and trail; and where
/// its blast lingers (`DisDLC06Tweaks_Explosion`: the Dead Eels' acid bottles, `DLC07_Proj_AcidBottle`)
/// how long (`m_fExplosionDuration`, s; 0: a plain blast), how often it looks for whom it catches
/// (`m_fDamageInterval`), the danger it leaves for longer (`m_fAdditionalDangerTime`), the rats it
/// kills (`m_fRatKillRadius`, m), how loud it is (`m_AINoiseLoudness`) and the lens effect on Corvo
/// caught in it (`m_pCameraEffectTweaks`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct GrenadeLook {
    pub mesh: String,
    pub trail: Option<u32>,
    pub linger: f32,
    pub interval: f32,
    pub extra_danger: f32,
    pub rat_kill: f32,
    pub loudness: String,
    pub lens: Option<u32>,
}

/// A part a character carries on a socket of its skeleton (its pawn's `m_pAttachmentsTweaks`: a
/// tallboy's whale oil tanks and shields): its look (`scene.props`, by name); a breakable one's
/// health (`m_Health`), the blows that break it outright (`m_pInstantBreakDamageTypes`) and those
/// it shrugs off (`m_pImmuneToDamageTypes`), and what happens when it breaks (a tank's blast).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcAttachment {
    pub socket: String,
    pub prop: String,
    pub health: f32,
    pub instant: Vec<String>,
    pub immune: Vec<String>,
    pub breaks: Option<BreakStep>,
    /// worn only sometimes (hats, masks, armour): the chance its group is worn at all, the group
    /// (0: always worn; else at most one of the group, by weight)
    #[serde(default = "one")]
    pub chance: f32,
    #[serde(default)]
    pub group: u8,
    #[serde(default = "one")]
    pub weight: f32,
    /// armour (`DisTweaks_Armor`): the damage types that knock it off, each anywhere on the
    /// body or only on its region (`m_DamageTypesThatKnockOff`, `m_bDamagesAnyRegion`)
    #[serde(default)]
    pub knock_off: Vec<(String, bool)>,
    /// and the damage it takes in its wearer's place (`m_DamageTypesToAbsorb`: each type, and
    /// whether only exactly it, not its kinds too), where (`m_ProtectedBodyRegion`: the head,
    /// else the body) and from which side (`m_ProtectedSide`: 1 the front, 2 the back, 0 any)
    #[serde(default)]
    pub absorb: Vec<(String, bool)>,
    #[serde(default)]
    pub absorb_head: bool,
    #[serde(default)]
    pub absorb_side: u8,
    /// its tweak and those it falls back on, as object paths (a tallboy's tank is the aim
    /// assist's `Twk_Attachment_Battery_Center_empty`)
    #[serde(default)]
    pub tweaks: Vec<String>,
}

fn one() -> f32 {
    1.0
}

/// One of a character's weapons (a `DisTweaks_Wep*`): its item attribute tweak's damage by
/// difficulty (`m_pAttributeTweak[1]`), and what it fires.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcWeapon {
    /// the tweak (`Twk_Inv_SwordEliteGuard`) and its class (`DisTweaks_WepSword`)
    pub name: String,
    pub class: String,
    pub melee: [f32; 4],
    pub ranged: [f32; 4],
    /// its projectile (`Twk_Proj_Bullet_Elite`): the damage it carries itself (else the
    /// weapon's, times its multiplier)
    pub projectile: String,
    pub projectile_damage: f32,
    pub projectile_mult: f32,
    /// the prefix of its holder's clips while it is out (`m_ItemPrefix`: `Sword_`, a butcher's
    /// saw's `Saw_`)
    #[serde(default)]
    pub prefix: String,
    /// its look in the hand (`m_pNPCSpecificTweaks.m_pEquippedMesh`, cooked as the prop
    /// `wep:<path>`), the socket it is held on (`m_Sockets[1]`) and the one it is put away on
    /// (`m_Sockets[2]`: the holster; a saw's, the same hand)
    #[serde(default)]
    pub mesh: String,
    #[serde(default)]
    pub socket: String,
    #[serde(default)]
    pub holster: String,
}

/// A character's eyes (its pawn's `m_pVisionTweak`, `DisTweaks_Vision`) and how its attention
/// to Corvo rises and falls (its brain's attention process: the `DisTweaks_PawnAttention` it
/// uses while he is an enemy it doesn't yet suspect, one it suspects, or no enemy).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Sight {
    /// it takes Corvo striking the neutral for an enemy's act (`DisTweaks_AIBrain.m_bProtectNeutrals`)
    #[serde(default)]
    pub protect_neutrals: bool,
    /// the noises that set it running (its panic behaviour's `m_HearNoise.m_ScaryNoises`: noise
    /// contexts, `Danger`, `AlarmBell`...; empty when the rule is off); none: no panic behaviour
    /// known
    #[serde(default)]
    pub scary: Option<Vec<String>>,
    /// its panic behaviour's other rules (`DisTweaks_AIBehavior_Panic`); none: no panic
    /// behaviour known
    #[serde(default)]
    pub panic: Option<PanicTweak>,
    /// focused vision: full horizontal angle (degrees), range (m), vertical scales up and down
    /// (of the half angle)
    pub inner: [f32; 4],
    /// peripheral vision, the same
    pub outer: [f32; 4],
    pub unsuspecting: Attention,
    pub suspecting: Attention,
    pub neutral: Attention,
    /// the attention level it acts on as aware of Corvo (`m_MinAttentionForAwareness`:
    /// 1 head track, 2 turn to face, 3 investigate, 4 busted)
    pub aware_level: u8,
    /// how it takes bodies (its attention process's corpse flags)
    #[serde(default)]
    pub corpses: CorpseFlags,
    /// its focused and peripheral vision while in a conversation (`m_pVisionTweak_InConversation`),
    /// as `inner` and `outer`; none: the same
    #[serde(default)]
    pub convo: Option<[[f32; 4]; 2]>,
}

impl Sight {
    /// Its focused and peripheral vision, in a conversation or not.
    pub fn cones(&self, convo: bool) -> (&[f32; 4], &[f32; 4]) {
        match (&self.convo, convo) {
            (Some([i, o]), true) => (i, o),
            _ => (&self.inner, &self.outer),
        }
    }
}

/// How a character takes bodies (`DisTweaks_AIBrainProcess_Attention`): none at all
/// (`m_bIgnoreAllCorpses`), those already looked over too (`m_bReactToHandledCorpses`), Corvo an
/// enemy once seen carrying one (`m_bBecomeEnemyIfSeeCorpseCarry`), suspecting once it sees any
/// (`m_bEscalateSuspicionIfSeeAnyCorpse`, on by default).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct CorpseFlags {
    pub ignore: bool,
    pub handled_too: bool,
    pub enemy_if_carried: bool,
    pub escalate: bool,
}

impl Default for CorpseFlags {
    fn default() -> Self {
        CorpseFlags { ignore: false, handled_too: false, enemy_if_carried: false, escalate: true }
    }
}

/// A panic behaviour's rules (`DisTweaks_AIBehavior_Panic`): which are on (by name, `m_` off:
/// `SeeEnemy`, `SeeRatSwarm`, `WitnessDeath`, `LastSurvivor`...), the last survivor's numbers,
/// how often it may panic, how near Corvo catches it, and what it does then.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct PanicTweak {
    pub rules: Vec<String>,
    /// `m_LastSurvivor`: `m_iSurvivorCount`, `m_iKillCount`, `m_fKillCountResetTimer` (s),
    /// `m_fFearDistanceFromKiller` (m)
    pub survivor: [f32; 4],
    /// `m_PanicCountLimit` (0: no limit)
    pub count_limit: u32,
    /// `m_fCowerReactionDistance` (m), `m_fFreeFlightTimer` (s)
    pub cower: f32,
    pub free_flight: f32,
    /// `m_eCaughtReaction`: `FleeAgain`, `Beg`, `Fight`
    pub caught: String,
}

/// `DisTweaks_PawnAttention`: attention (0..`max`) leaks away, seeing Corvo raises it, and its
/// level follows thresholds.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Attention {
    /// per second, out of sight (`m_fAttentionLeakRate`)
    pub leak: f32,
    pub max: f32,
    /// an enemy in sight stays in sight without a clear line within this (m,
    /// `m_fDistanceToLoseSight`)
    #[serde(default)]
    pub lose_sight: f32,
    /// the levels' (head track, turn to face, investigate, busted) start and stop thresholds
    pub levels: [[f32; 2]; 4],
    /// seeing Corvo's gain scale, by difficulty (`m_SeeingPawnAttentionIncreaseScalar_ToPlayer`)
    pub see: [f32; 4],
    /// gain per second while he touches it
    pub touch: f32,
    /// what nearness adds, over 1 - distance / the cone's range (`m_DistanceValueTuning`)
    pub distance: Tuning,
    /// what hearing an anomaly, a threat, danger, a death rattle, a cry for help, an alarm
    /// gives: (amount, the level it rises to at least: 0 none .. 4 busted, 5 max)
    pub heard: [(f32, u8); 6],
    /// finding a body, being attacked
    pub corpse: (f32, u8),
    pub attacked: (f32, u8),
    /// the reasons (`EDisAttentionChangeReasonType`, a bit each) that may take its attention to
    /// busted (`m_ReasonSettings[k].m_bCanIncreaseToBusted`)
    #[serde(default)]
    pub to_busted: u32,
    /// Corvo seen appearing by magic (`m_IncreaseForMagic`)
    #[serde(default)]
    pub magic: (f32, u8),
    /// an ally's fight within the group's reach, unseen (`m_IncreaseForAllyCombatTarget`), an ally
    /// seen searching and seen panicking (`m_IncreaseForAllySearchTarget`, `_AllyPanicTarget`)
    #[serde(default = "ally_default")]
    pub ally: [(f32, u8); 3],
    /// each level's stop rolled once for each brain within this either side
    /// (`m_AttentionThresholds[k].m_fStoppingVariance`)
    #[serde(default)]
    pub stop_variance: [f32; 4],
    /// a rise to busted refused without him in sight or touch, it this near (m) where it
    /// believes he is while he is farther from there (`m_fMinRangeToUnsightedBustedProxy`)
    #[serde(default)]
    pub proxy_range: f32,
    /// its leak while in a conversation (`m_fAttentionLeakRate_InConvo`); none: `leak`'s
    #[serde(default)]
    pub leak_convo: Option<f32>,
    /// an alarm bell it hears keeps ringing while its attention is above this level
    /// (`m_bAlarmsKeepRingingUntilNPCsLoseAttention`, `m_AlarmsKeepRingingAttentionLevel`); none: not
    #[serde(default)]
    pub alarm_keep: Option<u8>,
    /// an ally's request heard: to notice (`m_IncreaseForNoticeRequest`), to search
    /// (`m_IncreaseForSearchRequest`)
    #[serde(default = "request_default")]
    pub requests: [(f32, u8); 2],
}

/// The requests' increases as the guards' tweaks have them: to turning to look, to investigating.
fn request_default() -> [(f32, u8); 2] {
    [(0.0, 2), (0.0, 3)]
}

/// The allies' increases as the default tweak has them (`Twk_Attn_Default_Neutral`: a fight +1 to
/// investigating; a search, a panic, to turning to look).
fn ally_default() -> [(f32, u8); 3] {
    [(1.0, 3), (0.0, 2), (0.0, 2)]
}

/// One of Corvo's health effects (`DisPlayerHealthEffect`): below its share of his health, a
/// looping camera lens effect, with sounds as it comes and goes (his `m_BarkCues`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct HealthFx {
    pub name: String,
    pub threshold: f32,
    pub blend_in: f32,
    pub blend_out: f32,
    /// the lens effect's particle system
    pub lens: Option<u32>,
    /// sound events as it starts and ends
    pub on: Vec<String>,
    pub off: Vec<String>,
}

/// `DisVisCalcTuningParams`: a curve (points, or `scalar * x^exponent + bias`) whose value is
/// added to or multiplies the visibility being worked out.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Tuning {
    pub add: bool,
    pub scalar: f32,
    pub bias: f32,
    pub exponent: f32,
    /// (input, output), when the points stand in for the formula
    pub points: Vec<[f32; 2]>,
}

impl Tuning {
    pub fn value(&self, x: f32) -> f32 {
        if self.points.is_empty() {
            return self.scalar * x.max(0.0).powf(self.exponent) + self.bias;
        }
        let p = &self.points;
        if x <= p[0][0] {
            return p[0][1];
        }
        for w in p.windows(2) {
            if x <= w[1][0] {
                let t = (x - w[0][0]) / (w[1][0] - w[0][0]).max(1e-6);
                return w[0][1] + (w[1][1] - w[0][1]) * t;
            }
        }
        p[p.len() - 1][1]
    }
    /// fold into the value worked out so far
    pub fn apply(&self, v: f32, x: f32) -> f32 {
        if self.add {
            v + self.value(x)
        } else {
            v * self.value(x)
        }
    }
}

/// How visible Corvo is (`DisTweaks_PlayerVisibility`): his light value (normalised over the
/// range the map, a stealth volume or the scripts set) and his speed, through their curves, plus
/// his stance's bonus.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct PlayerVis {
    pub light: Tuning,
    pub speed: Tuning,
    /// sneaking counts as standing still (`m_bForceZeroSpeedWhileSneaking`)
    pub sneak_still: bool,
    /// the stances' bonuses: standing, walking, sprinting, sneaking, sliding, autocrouching,
    /// swimming, swimming on the surface (`m_fVisLevelBonus_*`)
    pub bonus: [f32; 8],
    /// the light values counted as darkest and brightest: everywhere
    /// (`Twk_GlobalPlayerVisSettings`), and on this map (`m_pMapPlayerVisSettings`)
    pub global: [f32; 2],
    pub map: Option<[f32; 2]>,
}

/// The lines' facial animations and the characters' faces (`facefx/<map>.json`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct FaceFx {
    /// by the line's id (its voice event `Play_<id>`)
    pub anims: std::collections::BTreeMap<String, FxAnim>,
    pub actors: Vec<FxActor>,
}

/// A line's face: curves by target (time, value, slope in, slope out; Hermite).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct FxAnim {
    pub blend_in: f32,
    pub blend_out: f32,
    pub curves: Vec<(String, Vec<[f32; 4]>)>,
}

/// A character's compiled face graph (nodes in evaluation order) and face bones.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct FxActor {
    pub name: String,
    pub nodes: Vec<FxNode>,
    pub bones: Vec<FxBone>,
}

/// A face graph node: its value is its curve's plus its inputs through their link functions
/// (input node, function: 1 linear (slope, offset), 2 quadratic, ...; parameters), clamped.
/// Kind 0 combines, 4 poses bones.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct FxNode {
    pub name: String,
    pub kind: u32,
    pub min: f32,
    pub max: f32,
    pub op: u32,
    pub inputs: Vec<(u32, u32, Vec<f32>)>,
}

/// A face bone and how far each bone-pose node moves it (Bevy frame, local to its parent).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct FxBone {
    pub name: String,
    pub links: Vec<FxBoneLink>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct FxBoneLink {
    pub node: u32,
    pub pos: [f32; 3],
    pub rot: [f32; 4],
    pub scale: [f32; 3],
}

/// A possessable creature's body and limits (`DisTweaks_Possessable`), in metres.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Possessable {
    /// the collision cylinder's half-height and radius
    pub height: f32,
    pub radius: f32,
    /// m/s on the ground and in the water
    pub ground_speed: f32,
    pub water_speed: f32,
    pub swim: bool,
    /// seconds by Possession level (1, 2)
    pub duration: [f32; 2],
    /// the Possession level needed
    pub level: u8,
    /// whether its possessor may use doors and the like (`m_bCanUseUsablesWhilePossessed`: a
    /// person, not an animal)
    #[serde(default)]
    pub usables: bool,
}

/// An AI voice: what it says on each dialog hook (barks), from its `DisDialogVoiceData`
/// and the dialog tree it voices.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct BarkVoice {
    pub name: String,
    pub hooks: Vec<BarkHook>,
    /// the dialogue tree the voice speaks (object path): the character's own conversations
    #[serde(default)]
    pub tree: String,
    /// the everyday voice of the same actor (`m_pMatchedGenericVoice`, object path), of a
    /// level's own voice
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub matched: String,
    /// its own recordings of the conversations' lines, by the recording the conversations name
    /// (the first voice's), where they differ
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub own: std::collections::BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct BarkHook {
    /// hook name without the `DDH_` prefix, e.g. "COMBAT_THREAT"
    pub hook: String,
    /// the lines it may say: (Wwise event, subtitle)
    pub lines: Vec<(String, String)>,
    /// each line's voice radius (m, `m_fVoiceRadius`) and whether its subtitle is a main one
    /// (`m_bMainSubtitle`: the barks are mostly authored 45 m and secondary)
    #[serde(default)]
    pub reach: Vec<(f32, bool)>,
    /// the hook node's class (`DisConv_Hook_<class>`: "SuspicionLevel", "Notice",
    /// "DeathMode"...; empty for a plain `DisConv_DialogHook`), whose outputs pick by what
    /// the speaker knows
    #[serde(default)]
    pub class: String,
    /// the lines (indices into `lines`) each of its outputs leads to
    #[serde(default)]
    pub by_output: Vec<Vec<u16>>,
    /// its graph from its outputs (`roots`: node per output, -1 none) to its lines, walked as
    /// the original walks it
    #[serde(default)]
    pub nodes: Vec<BarkNode>,
    #[serde(default)]
    pub roots: Vec<i32>,
    /// what each output answers, for a hook that picks its output by where the speaker is
    /// (`DisConv_Hook_Distraction.m_DistractionLinks`: the distractor actor's name, else its
    /// category, "Art", "TableSearch"...) or by the magic it saw
    /// (`DisConv_Hook_WitnessedMagic.m_MagicTypes`: the power's component class)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<(String, String)>,
    /// how near someone must come for each of its outputs (m: `DisConv_Hook_Distance`'s close,
    /// medium and far; `DisConv_Hook_SuspicionDist`'s one radius for all three)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<[f32; 3]>,
}

/// A node of a bark's graph and its outputs (node indices, -1 unlinked: nothing said).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct BarkNode {
    pub step: BarkStep,
    pub outs: Vec<i32>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum BarkStep {
    /// a line (index into the hook's `lines`): the walk ends there
    Line(u16),
    /// a branch as a conversation's (random by weights, in turn, a story flag...)
    Branch(KBranch),
    /// the speaker's suspicion (`DisConv_CheckSpeakerSuspicionLevel`): output 0 none, 1 some
    Suspicion,
    /// who it is (`DisConv_SpeakerInStoryGroup`): the first of `groups` (story group names) the
    /// speaker, or the one who set it off (`initiator`), is in, else the last output
    StoryGroup { initiator: bool, groups: Vec<String> },
    /// at most once in so many seconds (`DisConv_TimeLimit`), whoever speaks the tree
    /// (`m_bApplyGlobally`): output 0, else 1
    TimeLimit(f32),
    /// (each speaker's own)
    TimeLimitOwn(f32),
    /// an output of the tree raised (`DisConv_KismetActivateRemoteEvent`), and on
    Output(String),
    /// a conversation of the tree had (object path): the walk ends there
    Conversation(String),
    /// the chaos level against this one (`DisConv_CompareDarknessLevel`): output 0 the same, 1 a
    /// lower one, 2 a higher
    Darkness(i32),
    /// a story flag set (`DisConv_SetStoryFlag`), and on
    SetFlag(String),
    /// the walk given up to the character's next tree (`DisConv_TryFallbackTree`)
    Fallback,
    /// anything else: on along its first linked output (none: nothing said)
    Pass,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct MeshRef {
    pub name: String,
    pub file: String,
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// The simplified collision (`BodySetup.AggGeom` convex hulls, mesh space), which UE3
    /// collides pawns and traces with instead of the triangles (`UseSimpleBoxCollision`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub simple: Vec<Vec<[f32; 3]>>,
    /// it collides bodies with its simplified collision and has none: nothing walks against it
    /// or rests on it (shots and sight meet its triangles all the same)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hollow: bool,
    /// the surface of its simplified collision (`RB_BodySetup.PhysMaterial`), where it has one of
    /// its own
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body_surface: String,
    /// `simple` are a skinned mesh's bodies (its physics asset's): shots and sight meet them too
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bodies: bool,
    /// the sections left out of its collision triangles (`FStaticMeshElement.EnableCollision`)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unhit: Vec<u8>,
    /// a skinned mesh's lesser LODs, for a distance (`LODInfo.DisplayFactor`)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lods: Vec<MeshLod>,
    /// its dismemberment LOD (the last, its sections the mesh's `m_MaterialsToBodyParts`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gore: Option<GoreLod>,
    /// the bounds' sphere radius (m)
    #[serde(default)]
    pub radius: f32,
}

/// A lesser LOD: its mesh, its sections' materials, its display factor.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct MeshLod {
    pub mesh: u32,
    pub materials: Vec<u32>,
    pub display_factor: f32,
}

/// The dismemberment LOD: its mesh, its sections' materials and each section's body part
/// (`m_OwnerBone`: whose piece it is; `m_CutBone`: the cut it answers to; `m_bShowIfCut`: shown
/// only once cut, a stump's cap, else only while whole).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct GoreLod {
    pub mesh: u32,
    pub materials: Vec<u32>,
    pub parts: Vec<(String, String, bool)>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TextureRef {
    pub name: String,
    pub file: String,
    /// a render target (`TextureRenderTarget2D`: a scene capture's): its size, or the share of
    /// the screen it is (`m_ResolutionType`: `TRT_HALFSIZE` 0.5)
    #[serde(default)]
    pub render_target: Option<[f32; 3]>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Blend {
    #[default]
    Opaque,
    Masked,
    Translucent,
    Additive,
    Modulate,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct MaterialDef {
    pub name: String,
    pub diffuse: Option<u32>,
    pub normal: Option<u32>,
    pub specular: Option<u32>,
    pub emissive: Option<u32>,
    pub blend: Blend,
    pub two_sided: bool,
    pub unlit: bool,
    pub alpha_cutoff: f32,
    pub tint: [f32; 4],
    pub emissive_color: [f32; 3],
    /// True for collision-only / editor helper materials that should never render.
    pub invisible: bool,
    /// Procedural sky parameters (Dishonored "Skies_PMAT" family).
    #[serde(default)]
    pub sky: Option<SkyDef>,
    /// Water surface material.
    #[serde(default)]
    pub water: bool,
    /// Opacity for translucent materials without an opacity texture.
    #[serde(default)]
    pub opacity: Option<f32>,
    /// Texture coordinate tiling of the diffuse layer (UV0).
    #[serde(default = "unit_uv")]
    pub uv_scale: [f32; 2],
    /// Tiling of the normal map (generic_PMAT tiles it independently of the diffuse).
    #[serde(default = "unit_uv")]
    pub normal_uv_scale: [f32; 2],
    /// Second diffuse layer blended in through a mask (generic_PMAT "D2" variation).
    #[serde(default)]
    pub layer: Option<LayerDef>,
    /// The original compiled material (shader map of the reference shader cache).
    #[serde(default)]
    pub ue3: Option<Ue3Material>,
    /// Physical surface (`Phm_<surface>`, e.g. "Stone"; empty = none): footsteps, impacts.
    #[serde(default)]
    pub surface: String,
}

/// A door's sounds: the notifies of its open / close animations, and the locked / unlocked
/// events of its tweaks.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct DoorSounds {
    /// how much it muffles the sound through its doorway when shut, for Corvo and for the AI
    /// (its tweak's `m_fPlayerSoundOcclusion`, `m_fAISoundOcclusion`)
    #[serde(default)]
    pub occlusion: [f32; 2],
    pub open: Vec<(f32, String)>,
    pub close: Vec<(f32, String)>,
    pub locked: String,
    pub unlocked: String,
    /// locked as the level starts (`m_bLocked`), and the keys that open it (`m_MatchingKeys`:
    /// "Art Dealer's Safe Combination")
    #[serde(default)]
    pub locked_start: bool,
    /// it can be broken down (its tweak's `m_pBreakSteps` authored: a wooden door Windblast
    /// smashes); else a locked one shows `crosshair_unbreakableLockedDoor`
    #[serde(default)]
    pub breakable: bool,
    #[serde(default)]
    pub keys: Vec<String>,
    /// its words, from its tweaks: `name` (`m_Name`: "Door"), `open` (`m_InteractText`), `close`
    /// (`m_DoorCloseCW`'s override), `unlock` (`m_UnlockInteractText`), `keyhole`
    /// (`m_AltInteractText`), `focus_locked` (`m_FocusLockedMessage`: "Blocked from the other
    /// side"), `locked` (`m_LockedMessage`, used while locked)
    #[serde(default)]
    pub texts: std::collections::BTreeMap<String, String>,
    /// a breakable door's health (`m_Health`), the least blow that wears it (`m_DamageThreshold`)
    /// and what happens when it breaks (its last `m_DoorBreakSteps`: the wood's sound, the
    /// splinters, the pieces)
    #[serde(default)]
    pub health: f32,
    #[serde(default)]
    pub threshold: f32,
    #[serde(default)]
    pub breaks: Option<BreakStep>,
    /// open as the level starts (`m_InitialDoorState`: `DDS_Opened_CW` is `Some(true)`): the
    /// Prison cell's door, open for the interrogation
    #[serde(default)]
    pub open_start: Option<bool>,
    /// Wind Blast can slam it open (no break steps, or a broken mesh to them: the metal, sewer
    /// and cell doors, the window doors); with a slam stage of its own (`m_DoorSlamOpenCW`'s
    /// sequence: else it opens as used), and that sequence's sounds (`Player_Windblast_Cw`)
    #[serde(default)]
    pub slams: bool,
    #[serde(default)]
    pub slam_stage: bool,
    #[serde(default)]
    pub slam: Vec<(f32, String)>,
}

/// Music director settings of a map (`DisTweaks_MusicEvents`, from the map info): the
/// Wwise state events for each situation and what triggers them.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct MusicEvents {
    pub exploration: String,
    pub suspense: String,
    pub rat_attack: String,
    /// by combat intensity level
    pub combat: Vec<String>,
    /// near / far pursuers
    pub chase: Vec<String>,
    /// intensity thresholds of the combat levels
    pub combat_intensity: Vec<f32>,
    /// intensity each fighting enemy adds, by enemy class
    pub contribution: Vec<f32>,
    /// metres
    pub suspense_range: f32,
    pub chase_time: f32,
    /// metres, near / far
    pub chase_range: Vec<f32>,
}

/// Texture slot value of a render target (scene captures): its clear colour, black.
pub const TEX_BLACK: u32 = u32::MAX;

/// A material rendered with its original (translated) shaders.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Ue3Material {
    /// index of the shader map in the cooked shader library (`shaders.bin`)
    pub map: u32,
    /// values of the shader map's parameter nodes, in `shadercache::param_nodes` order
    pub params: Vec<[f32; 4]>,
    /// those parameters' names (what the level scripts set: `SeqAct_SetMatInstScalarParam`)
    #[serde(default)]
    pub param_names: Vec<String>,
    /// texture of each pixel `Texture2D_N` expression
    pub textures: Vec<Option<u32>>,
    /// indices into `Scene::cubes` (or `TEX_BLACK`)
    pub cube_textures: Vec<Option<u32>>,
    /// the material's own blend mode (`MaterialDef.blend` is adjusted for the fallback path)
    pub blend: Blend,
    pub two_sided: bool,
    pub unlit: bool,
    /// it blooms (`MaterialInterface.bHasBloomPart`): drawn into the bloom parts with its shader
    /// map's `TBloomPartMesh` shaders
    #[serde(default)]
    pub bloom: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct LayerDef {
    /// Variation diffuse texture (None = flat `color`).
    pub texture: Option<u32>,
    pub color: [f32; 4],
    pub tiling: f32,
    /// Blend mask texture, sampled at UV0 * `mask_tiling`, channel `mask_channel`.
    pub mask: Option<u32>,
    pub mask_channel: u32,
    pub mask_tiling: f32,
    pub mask_power: f32,
    /// Multiply the base by the variation instead of cross-fading to it.
    pub multiply: bool,
}

fn unit_uv() -> [f32; 2] {
    [1.0, 1.0]
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct SkyDef {
    pub top: [f32; 3],
    pub bottom: [f32; 3],
    pub horizon: [f32; 3],
    pub horizon_intensity: f32,
    pub horizon_exponent: f32,
    pub gradient_power: f32,
    pub clouds: Option<u32>,
    pub clouds_color: [f32; 4],
    pub clouds_visibility: f32,
    pub clouds_speed: f32,
    pub clouds2: Option<u32>,
    pub clouds2_color: [f32; 4],
    pub clouds2_visibility: f32,
    pub clouds2_speed: f32,
    pub storm: Option<u32>,
    pub storm_color: [f32; 3],
    pub storm_intensity: f32,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct LightMapRef {
    /// Directional coefficient textures (UE3 stores 2-3).
    pub textures: Vec<u32>,
    pub scales: Vec<[f32; 4]>,
    pub coord_scale: [f32; 2],
    pub coord_bias: [f32; 2],
}

/// What an instance stops (`Instance.blocks`), as its component's `m_CollisionTraceTypes`
/// (`DisPrimTraceMask`) and its actor say: Corvo's movement; the other characters'; loose
/// things, bodies among them (`BlockRigidBody`); shots, blades and the crosshair; sight; the
/// light reaching Corvo (`CastShadow`). And one Corvo can't climb onto
/// (`m_bRejectPlayerMantle`).
pub const BLOCK_CORVO: u8 = 1;
pub const BLOCK_NPC: u8 = 2;
pub const BLOCK_LOOSE: u8 = 4;
pub const BLOCK_SHOT: u8 = 8;
pub const BLOCK_SIGHT: u8 = 16;
pub const BLOCK_LIGHT: u8 = 32;
pub const NO_CLIMB: u8 = 64;

fn blocks_all() -> u8 {
    BLOCK_CORVO | BLOCK_NPC | BLOCK_LOOSE | BLOCK_SHOT | BLOCK_SIGHT | BLOCK_LIGHT
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Instance {
    pub mesh: u32,
    /// Per-section material ids.
    pub materials: Vec<u32>,
    /// Column-major 4x4 world matrix.
    pub transform: [f32; 16],
    pub visible: bool,
    /// collides as the level starts (`bCollideActors`, `CollideActors`); else its `blocks` are
    /// what it stops once the scripts change its collision
    pub collide: bool,
    /// `BLOCK_*`
    #[serde(default = "blocks_all")]
    pub blocks: u8,
    /// the surface it is made of whatever its materials say (`PhysMaterialOverride`)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub surface: String,
    pub cast_shadow: bool,
    pub dynamic: bool,
    pub actor: String,
    pub class: String,
    pub lightmap: Option<LightMapRef>,
    /// Dominant (sun) light relevance: 0 = fully shadowed/irrelevant, 1 = use `sun_shadow`
    /// precomputed visibility, 2 = fully lit.
    #[serde(default)]
    pub sun: u8,
    #[serde(default)]
    pub sun_shadow: Option<LightMapRef>,
    /// the dominant spot / point lights' static (distance field) shadow maps on it:
    /// (light index, shadow map)
    #[serde(default)]
    pub light_shadows: Vec<(u32, LightMapRef)>,
    /// lights it is not lit by at all (`IrrelevantLights`)
    #[serde(default)]
    pub irrelevant_lights: Vec<u32>,
    /// the reflections it shows in (its component's `ReflectionChannels`, `REFLECT_*` bits)
    #[serde(default)]
    pub reflect: u16,
    /// its translucent surfaces' place in the drawing order (`RANK_ABOVE_WATER`)
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rank: i8,
    /// the instance drawn in its stead from afar (`ReplacementMassiveLOD`: Dunwall Tower's
    /// houses as one)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub far_lod: Option<u32>,
    /// one such: from how far (m, `MassiveLODDistance`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub far_from: Option<f32>,
    /// what Dark Vision makes of it (its actor's): none, or how it is shown
    #[serde(default)]
    pub soul: Option<Soul>,
    /// the vertex colours painted on this instance (`OverrideVertexColors`: the towers'
    /// intro boats' foam trails, the sewers' water), RGBA, one per vertex of its mesh
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<Vec<[u8; 4]>>,
}

/// How Dark Vision shows an actor (its `IDisSoulRenderInterface`: `IsSoulVisible`,
/// `UpdateSoul`'s `DisSoulMaterial`): as a soul (`DSM_Soul`, 0), an item (`DSM_Item`, 1) or a
/// mechanism (`DSM_Mechanic`, 2), from the power's first level (`m_bVisibleAtLevel1`) or else at
/// its second.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Soul {
    pub kind: u8,
    pub level1: bool,
}

/// `RenderingChannelContainer`'s fields, as bits (`Instance::reflect`, `Reflection::channels`).
pub const REFLECT_CHANNELS: [&str; 17] = ["BSP", "Static", "Dynamic", "Skeletal", "Foliage", "Particles", "Sprites", "Decals", "Group_1", "Group_2", "Group_3", "Group_4", "Group_5", "Group_6", "Group_7", "Group_8", "Group_9"];

/// A lens flare (`LensFlareSource`: a candle's glow): its `LensFlare`'s source element, drawn
/// over the scene (`SDPG_Foreground`) facing the view, faded as it is hidden, shaded as
/// `LensFlare_PMAT` does: a round glow `max(0, 1 - 2|uv - 1/2|)^power`, dimmer away from the
/// screen's middle, in the element's colour times the material's, clamped, added.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct LensFlareDef {
    pub position: [f32; 3],
    /// the element's size (m), opacity and colour (`Size` x `Scaling`, `Alpha`, `Color`)
    pub size: f32,
    pub alpha: f32,
    pub color: [f32; 3],
    /// its scale and opacity by the view's distance (UE units: `DistMap_Scale`, `DistMap_Alpha`)
    #[serde(default)]
    pub dist_scale: Option<Dist>,
    #[serde(default)]
    pub dist_alpha: Option<Dist>,
    /// the radial distance to the screen's corner (`bNormalizeRadialDistance`)
    pub normalize: bool,
    /// the material's colour (`L_LensFlare_Color` times its alpha), `L_LensFlare_Power`,
    /// `L_Radial_Distance_Factor`, opacity range (`L_Minimum_Opacity`, `L_Maximum_Opacity`)
    pub tint: [f32; 3],
    pub power: f32,
    pub radial: f32,
    pub opacity: [f32; 2],
    /// its pulse (`Lg_Enable_Glowing_LensFlare`: |range sin(2 pi speed t) + base|): speed,
    /// range, base
    #[serde(default)]
    pub glow: Option<[f32; 3]>,
}

/// A planar reflection (`SceneCaptureReflectActor`): the render target it draws into (a texture
/// the water's materials sample at the screen's place), its mirror plane, the channels it
/// shows (`ReflectionChannels`: often only the meshes put in `Group_1`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Reflection {
    pub texture: u32,
    pub point: [f32; 3],
    pub normal: [f32; 3],
    pub channels: u16,
    /// drawing from the start (its capture's `bEnabled`: some the scripts switch on and off,
    /// `SeqAct_Toggle` on its actor), and that actor's name
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub actor: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightKind {
    Point,
    Spot,
    Directional,
    Sky,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Light {
    pub kind: LightKind,
    pub position: [f32; 3],
    pub direction: [f32; 3],
    pub color: [f32; 3],
    pub brightness: f32,
    pub radius: f32,
    pub falloff: f32,
    pub inner_cone: f32,
    pub outer_cone: f32,
    pub shadows: bool,
    pub enabled: bool,
    /// True if the light only affects dynamic objects in the original (baked otherwise).
    pub dynamic: bool,
    pub actor: String,
    /// a dominant light: lights through its static shadow maps (`Instance::light_shadows`)
    #[serde(default)]
    pub dominant: bool,
    /// its light shafts (`bRenderLightShafts`)
    #[serde(default)]
    pub shafts: Option<LightShafts>,
    /// it lights characters as they go (their light environments) rather than through the
    /// precomputed light volume: a sky, directional, dominant, movable or toggleable light, or
    /// one for characters only (`LightingChannels.Static` off)
    #[serde(default)]
    pub live: bool,
    /// the rats keep out of it while it's lit (its actor's `DisRatLightComponent`): how far (m)
    #[serde(default)]
    pub rat_light: Option<f32>,
}

/// A light's shafts (`LightComponent`'s): how far the occlusion reaches (m), the bloom's scale,
/// threshold, screen blend threshold and tint (linear), the radial blur (0-1) and how dark the
/// occluded parts go.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct LightShafts {
    pub occlusion_range: f32,
    pub bloom_scale: f32,
    pub bloom_threshold: f32,
    pub screen_blend_threshold: f32,
    pub tint: [f32; 3],
    pub radial_blur: f32,
    pub darkness: f32,
    /// how far from the world's origin, against its direction, a directional light's shafts come
    /// from (`TraceDistance`, m)
    #[serde(default)]
    pub trace: f32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct PlayerStart {
    pub position: [f32; 3],
    pub yaw: f32,
    pub tag: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Spawner {
    pub name: String,
    pub position: [f32; 3],
    pub yaw: f32,
    pub pawn: String,
    pub route: Option<u32>,
    pub spawn_on_begin_play: bool,
    #[serde(default)]
    pub npc_type: Option<u32>,
    /// Spawned by a level script action that runs when the level loads.
    #[serde(default)]
    pub script_start: bool,
    /// story group override of this spawner (`Twk_ID_...`)
    #[serde(default)]
    pub story_group: String,
    /// what can be picked from its pocket (`m_pStealablePickup`): a pickup index
    #[serde(default)]
    pub stealable: Option<u32>,
    /// the faction its character takes instead of the pawn's (`m_pFactionTweakOverride`),
    /// and whether that one is Corvo's enemy
    #[serde(default)]
    pub faction: Option<(String, bool)>,
    /// what it makes knows of Corvo from the start (`m_bAwareOfPlayerUponStartup`)
    #[serde(default)]
    pub aware: bool,
    /// its squad (`m_Squad`: whose flee points it uses, who it calls for help, which routes it
    /// may walk)
    #[serde(default)]
    pub squad: String,
    /// what it makes sets out on patrol (`m_bPatrolUponStartup`)
    #[serde(default)]
    pub patrol: bool,
    /// what it makes can flee (`m_bCapableOfFleeing`)
    #[serde(default = "yes")]
    pub can_flee: bool,
    /// spawns when the alarm reaches this (`m_SpawnAtSuspicionLevel`: `DAISL_Suspecting`...)
    #[serde(default)]
    pub spawn_at: Option<String>,
    /// spawns when its squad calls for help (`m_bSpawnOnHearHelpRequest`)
    #[serde(default)]
    pub spawn_on_help: bool,
    /// a grave hound that lies as its skull till disturbed (`m_bStartAsSkull`)
    #[serde(default)]
    pub start_as_skull: bool,
    /// it comes into the world dead (`m_bSpawnDead`), lying, sitting or hanging as its pose says
    /// (`m_DeadPoseAnimName` of `m_pDeadPoseAnimSet`, which its type's sets take in: a body against a
    /// wall, `Corpses_DeathPose_OnWall2`; Martin dying at the Lighthouse, `Martin_Sc_Lighthouse_Death_Loop`);
    /// empty where it names none
    #[serde(default)]
    pub dead_pose: Option<String>,
    /// may spawn while Corvo sees the spot (`m_bCanSpawnWhenVisible`) / is near it
    /// (`m_bCanSpawnWhenPlayerNear`)
    #[serde(default)]
    pub spawn_visible: bool,
    #[serde(default)]
    pub spawn_near: bool,
    /// the volumes what it makes keeps within (`m_TetherVolumes`: `scene.volumes`)
    #[serde(default)]
    pub tether: Vec<u32>,
    /// a travel spawner's (`DisTravelSpawner`): the travel destinations (player starts' tags) it
    /// brings pursuers in at (`m_PlayerTravelLocationTags`)
    #[serde(default)]
    pub travel_tags: Vec<String>,
    /// a voice of the level's own for what it makes (`m_pDialogVoiceData`: `scene.barks`), whose
    /// tree is asked before its everyday one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<u32>,
    /// the least time between two it makes (s: `m_fDelayBetweenSpawnsOverride`)
    #[serde(default)]
    pub delay: f32,
    /// the body it makes (`m_bSpawnDead`) is only out cold (`m_bTreatAsKnockedOut`)
    #[serde(default)]
    pub knocked_out: bool,
    /// the body it makes is still to be found by the guards (`m_bSpawnDead_AlreadyHandled` false;
    /// the class's own, true, has them pass it by)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unhandled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Route {
    pub name: String,
    /// `RouteType`: `ERT_Linear`, `ERT_PingPong`, `ERT_Circle` (the class's default), `ERT_Random`
    pub kind: String,
    pub points: Vec<[f32; 3]>,
    /// each point's stop: how long a guard stands there (`m_fGuardDuration`, s; 0 passes it
    /// by; -1 for ever, `m_bGuardForever`)
    #[serde(default)]
    pub stops: Vec<f32>,
    /// each point's facing for a guard there (its `Rotation`'s yaw, Bevy radians; none where
    /// `m_bDirectionMatters` is off)
    #[serde(default)]
    pub yaws: Vec<Option<f32>>,
    /// what a guard at each point watches in turn (`m_WatchPoints`: `DisGuardWatchPoint`s,
    /// their places and `m_fMinWatchTime` / `m_fMaxWatchTime`), and in what order
    /// (`m_WatchPointOrdering`: 0 in turn, 1 back and forth, 2 at random)
    #[serde(default)]
    pub watch: Vec<Vec<([f32; 3], [f32; 2])>>,
    #[serde(default)]
    pub watch_order: Vec<u8>,
    /// its points' actors (the scripts name them)
    #[serde(default)]
    pub point_names: Vec<String>,
    /// where the route actor itself stands (its adoption range is from here)
    #[serde(default)]
    pub at: [f32; 3],
    /// how many times round before a guard looks for a neglected route (`m_PatrolAttentionSpan`)
    #[serde(default)]
    pub span: Option<i32>,
    /// who may take it: at most so many at once (`m_Capacity`; none: any number), of these
    /// squads (`m_SupportedSquads`; none: any), within so far of it (`m_AdoptionRange`, m)
    #[serde(default)]
    pub capacity: Option<u32>,
    #[serde(default)]
    pub squads: Vec<String>,
    #[serde(default)]
    pub range: Option<f32>,
    /// not to be taken until the scripts make it so (`m_bIsActive` false)
    #[serde(default)]
    pub inactive: bool,
    /// how long it may go unwalked before it draws a guard (`m_NeglectThreshold`, s)
    #[serde(default)]
    pub neglect: Option<f32>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Pickup {
    pub name: String,
    pub class: String,
    pub kind: String,
    pub position: [f32; 3],
    pub instance: Option<u32>,
    /// the abstract item it gives (`m_pAbstractItem`: a note, a clue...) as `Group.Name`
    #[serde(default)]
    pub item: String,
    /// Ammunition (`m_AmmoRanges`: the index is the ammo type — 0 bullets, 1 explosive
    /// bullets, 2 bolts, 3 sleep darts, 4 incendiary bolts, 5 springrazors, 6 grenades,
    /// 7 sticky grenades — and the amount)
    #[serde(default)]
    pub ammo: Vec<(u8, u32)>,
    /// Lower bounds for variable ammunition ranges. Missing entries equal `ammo`'s
    /// upper bound, keeping older cooked maps and fixed pickups unchanged.
    #[serde(default)]
    pub ammo_min: Vec<(u8, u32)>,
    /// Food's original `m_HealthChange`; absent in older cooked maps.
    #[serde(default)]
    pub food_health: Option<u32>,
    /// its own sound as it is taken (its tweak's `m_pPickupSoundEvent`)
    #[serde(default)]
    pub sound: String,
    /// what the prompt calls it (its tweak's interactable `m_Name`: "Tyvian Ore")
    #[serde(default)]
    pub label: String,
    /// how many (`m_Quantity`), and whether they're coins (`Coins_AbsItm`: pouches, valuables)
    #[serde(default)]
    pub quantity: u32,
    #[serde(default)]
    pub coins: bool,
    /// made by a level script's actor factory (`DisActorFactoryTweakObj`): not there until
    /// the script spawns it, at its spawn point
    #[serde(default)]
    pub factory: bool,
    /// the key it is (`DisKey_Base.m_Name`: what doors' `m_MatchingKeys` name)
    #[serde(default)]
    pub key: String,
    /// Dark Vision shows it, an item (`m_bIsKeyItemOverride`, or its tweak's `m_bIsKeyItem`)
    #[serde(default)]
    pub key_item: bool,
    /// the inventory item a weapon pickup gives (`DisTweaks_InventoryPickup.m_pItem`:
    /// `Twk_Inv_PistolEliteGuard_Player`, the Prison's sword)
    #[serde(default)]
    pub inv_item: String,
    /// its prompt lying in the world (its interactable's `m_InteractText`: "`GBA_Use` Pick
    /// up", food's "`GBA_Use` Eat")
    #[serde(default)]
    pub verb: String,
    /// not to be taken while possessing someone, and its words for it (`m_bNotUsableWhilePossessing`,
    /// `m_NotUsableWhilePossessingInteractText`: the runes' alone)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_host: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Volume {
    pub kind: String,
    pub name: String,
    /// Convex hulls as world-space point clouds.
    pub hulls: Vec<Vec<[f32; 3]>>,
    /// a water volume: how it behaves
    #[serde(default)]
    pub water: Option<Water>,
    /// a stealth volume (`DisStealthVolume`): the light range it sets for Corvo's visibility
    /// (darkest, brightest) and its priority
    #[serde(default)]
    pub stealth: Option<[f32; 3]>,
    /// a forbidden zone (`DisForbiddenZone`): whose it is, who mustn't be in it
    #[serde(default)]
    pub zone: Option<ForbiddenZone>,
    /// a possession volume Corvo can't leave his host in (`DisPossessionVolume`
    /// `m_bDisallowUnpossession`)
    #[serde(default)]
    pub no_unpossess: bool,
    /// a physics volume's pain (`bPainCausing`) and push (`ZoneVelocity`, m/s; not a water's
    /// current), and its rank among those it overlaps (`Priority`)
    #[serde(default)]
    pub pain: Option<VolumePain>,
    #[serde(default)]
    pub push: Option<[f32; 3]>,
    #[serde(default)]
    pub priority: i32,
    /// colliding with nothing as the level starts (`bCollideActors` false): its pain and push
    /// wait for the scripts to turn its collision on (`SeqAct_ChangeCollision`)
    #[serde(default)]
    pub off: bool,
}

/// What a physics volume hurts: `DamagePerSec` every `PainInterval` (s), and as one enters with
/// `bEntryPain`.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct VolumePain {
    pub per_sec: f32,
    pub interval: f32,
    pub entry: bool,
}

/// A room of the sound propagation (`DishonoredAudioVolume`): where it is, the reverb it gives
/// (`m_Environment`), the ambience state entering it sets (`m_pSoundEvent`: the drone of the
/// street, of an interior), inside or out (`m_VolumeKind`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct AudioCell {
    pub name: String,
    pub hulls: Vec<Vec<[f32; 3]>>,
    pub environment: String,
    pub state_event: String,
    pub interior: bool,
    /// no rats come for the bodies in it (`m_bAllowRandomRatSwarm` off)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_rats: bool,
}

/// A doorway between two rooms (`DishonoredAudioPortal`): its rectangle, the rooms, how much it
/// muffles what passes through for Corvo and for the AI (`m_fOcclusion_HeardByPlayer`,
/// `m_fOcclusion_HeardByAI`; the scripts and the doors in it add theirs).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct AudioPortal {
    pub name: String,
    pub corners: [[f32; 3]; 4],
    pub cells: [Option<u32>; 2],
    pub occlusion: [f32; 2],
}

/// A forbidden zone: the owning factions treat the forbidden ones found in it as enemies.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ForbiddenZone {
    pub owners: Vec<String>,
    pub forbidden: Vec<String>,
    pub enabled: bool,
}

/// The AI's places in a level.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct AiMarkers {
    /// guards' watch points (`DisGuardWatchPoint`): where, how long they watch (min, max s)
    pub watch: Vec<WatchPoint>,
    /// flee points (`DisFleePointActor`, its `DisFleeComponent`)
    pub flee: Vec<FleePoint>,
    /// where guards stand to look into a hideout (`DisHideoutAccessPoint`): position and yaw
    pub hideout_access: Vec<[f32; 4]>,
    /// ambush points (`DisAmbushPoint`)
    pub ambush: Vec<AmbushPoint>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct WatchPoint {
    pub position: [f32; 3],
    pub time: [f32; 2],
}

/// Where a squad's members flee (to raise the alarm), and the point after it.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct FleePoint {
    pub name: String,
    pub position: [f32; 3],
    pub yaw: f32,
    pub squads: Vec<String>,
    pub next: Option<u32>,
}

/// Where a character lies in wait, and the area it springs on (a box along its direction,
/// metres).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct AmbushPoint {
    pub name: String,
    pub position: [f32; 3],
    pub yaw: f32,
    /// the area's direction (radians, the game's yaw), length, width, top and bottom
    pub area: [f32; 5],
}

/// A water volume (`DishonoredWaterVolume` and its `DishonoredWaterVolumeInfo`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Water {
    /// the current (`ZoneVelocity`, m/s)
    pub current: [f32; 3],
    /// `FluidFriction`
    pub friction: f32,
    /// splashes going in, softest first: (speed from which it plays (m/s), sound event,
    /// particle system)
    pub entry: Vec<(f32, String, Option<u32>)>,
    /// what's heard climbing out
    pub exit: String,
    /// the loop heard under water, and the event that stops it
    pub underwater: (String, String),
    /// the colour grade under water (`m_PpOverride`)
    pub grade: Option<PostProcess>,
    /// the fog under water (`m_FogComponent`)
    pub fog: Option<Fog>,
    #[serde(default)]
    pub fog_layer: Option<FogLayer>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Fog {
    pub color: [f32; 3],
    pub start: f32,
    pub end: f32,
    pub density: f32,
}

/// A river krust (`DisRiverKrust` + `DisTweaks_RiverKrust`): a shellfish clamped to a
/// wall that opens to spit acid at whoever comes within its aggressive range and shuts tight
/// when they come close; vulnerable only while open.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Krust {
    pub position: [f32; 3],
    /// UE rotator (the shell's facing)
    pub rotation: [i32; 3],
    pub scale: f32,
    pub npc_type: Option<u32>,
    /// ranges (m): defensive enter / exit, aggressive enter / exit
    pub defensive: [f32; 2],
    pub aggressive: [f32; 2],
    /// spit damage by difficulty
    pub damage: [f32; 4],
    pub health: f32,
    /// seconds before the first volley and between volleys, shots per volley
    pub first_volley: [f32; 2],
    pub between_volleys: [f32; 2],
    pub shots: [u32; 2],
    /// spit speed (m/s) and gravity (fraction)
    pub speed: [f32; 2],
    pub gravity: f32,
    /// the spit's trail (particle system)
    pub trail: Option<u32>,
    /// the pearl inside (coins)
    pub loot_coins: u32,
    #[serde(default)]
    pub name: String,
    /// the sequence of each animation state (`ERiverKrustAnimState`)
    #[serde(default)]
    pub anims: Vec<KrustAnim>,
    /// seconds before it shuts when someone comes close, before it opens again once they
    /// have gone, before it calms down once they're out of range; how long a hit keeps it shut
    #[serde(default)]
    pub defensive_delay: [f32; 2],
    #[serde(default)]
    pub defensive_exit_delay: [f32; 2],
    #[serde(default)]
    pub aggressive_exit_delay: [f32; 2],
    #[serde(default)]
    pub reaction: [f32; 2],
    /// the cone it can spit in (degrees)
    #[serde(default)]
    pub fire_angle: f32,
    /// target distances (m) mapped onto the spit's speed range
    #[serde(default)]
    pub speed_distance: [f32; 2],
    /// chance of aiming true, and leading a moving target
    #[serde(default)]
    pub accurate: f32,
    #[serde(default)]
    pub lead: bool,
    /// damage multipliers by damage type: open, and shut in its shell
    #[serde(default)]
    pub filters: Vec<(String, f32)>,
    #[serde(default)]
    pub protected_filters: Vec<(String, f32)>,
    /// the stalk it grows on (`Stalk_Attach`) and its pearl (`Pearl_Big`): mesh, materials
    #[serde(default)]
    pub stalk: Option<(u32, Vec<u32>)>,
    #[serde(default)]
    pub pearl: Option<(u32, Vec<u32>)>,
    #[serde(default)]
    pub pearl_name: String,
    /// how long Pull tears at it before it comes away (`m_fPullDuration`: The Brigmore Witches')
    #[serde(default)]
    pub pull_duration: f32,
}

/// A part of a tripwire trap: a wire across the way (`DisTripwire` + `DisTweaks_Tripwire`) or a
/// launcher on its tripod (`DisProjectileLauncher` + `DisTweaks_ProjectileLauncher`). Tripping
/// the wire raises its `DisSeqEvent_Tripwire`; the level's script fires the launchers
/// (`DisSeqAct_ActivateProjectileLauncher`). A launcher can be disarmed for its ammunition.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Trap {
    pub name: String,
    pub launcher: bool,
    pub position: [f32; 3],
    /// UE rotator
    pub rotation: [i32; 3],
    pub scale: f32,
    /// its mesh and animations, as a character type
    pub npc_type: Option<u32>,
    /// the tripped (firing) sequence and the disarming one
    pub fire_anim: String,
    pub disarm_anim: String,
    /// the prompt: what it's called, the verb, the message once used
    pub label: String,
    pub verb: String,
    pub used_message: String,
    /// a launcher: what it aims at (`m_pTarget`), the socket it shoots from, and when in the
    /// firing sequence it shoots (`DishonoredNotify_FireProjectile`)
    pub target: Option<[f32; 3]>,
    pub socket: String,
    pub fire_at: f32,
    /// the shot: speed (m/s), damage on a direct hit, gravity multiplier, trail, its in-air
    /// sound, and its blast when it explodes
    pub speed: f32,
    pub damage: f32,
    pub gravity: f32,
    pub trail: Option<u32>,
    pub fly_sound: String,
    pub blast: Option<TrapBlast>,
    /// the sequences' particle notifies: (socket, system) firing and disarming
    pub fire_fx: Option<(String, u32)>,
    pub disarm_fx: Option<(String, u32)>,
    /// what disarming it gives (`m_HarvestedAmmo`: ammo type, amount)
    pub harvest: Vec<(u8, u32)>,
}

/// A place characters stop at on their rounds (`DisNPCDistractor` and its
/// `DisNPCDistractionComponent`): passing within its range (and sight of it), a calm one may
/// stop and play its scene (a "soiree": scavenging the ground, leaning on a railing), then
/// go on; the level scripts hear of it (`DisSeqEvent_Distracted`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Distractor {
    pub name: String,
    pub position: [f32; 3],
    pub yaw: f32,
    /// how near (m), whether it must be seen, the wait before it draws anyone again (s)
    pub range: f32,
    pub los: bool,
    pub cooldown: f32,
    /// the chance a calm / a wary passer-by stops (`m_SuspicionLvl1_Chances`,
    /// `m_SuspicionLvl234_Chances` `m_fChanceToAnimate`)
    pub chance: f32,
    pub chance_wary: f32,
    /// the patrol routes it draws from (route actor names; none: any)
    pub routes: Vec<String>,
    /// the kinds of characters it draws, and those it doesn't (pawn tweaks' names, the
    /// characters' own or those they fall back on: `m_DistractablePawnTweaks`, none: any;
    /// `m_NonDistractablePawnTweaks`)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not: Vec<String>,
    /// how often it tries again those still about it (s, `m_fDistractionPulseTime`; none: once as
    /// each comes within its range)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pulse: Option<f32>,
    /// its scene (`kismet.matinees`), the places its groups stand for, and how many times
    /// each section repeats (pin, min, max)
    pub matinee: Option<u32>,
    pub marks: Vec<(String, [f32; 3])>,
    pub loops: Vec<(String, u32, u32)>,
    /// without a scene: the animation (prefix + `In`, `Loop`, `Out`) and how long it loops
    pub anim: String,
    pub time: [f32; 2],
    /// what it is (`m_DistractionCategory`: "Art", "Fireplace", "TableSearch"; empty for none),
    /// which the passer-by's word on it answers (else `anim` past its `Distraction_`)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    /// the chance a calm / a wary passer-by looks at it instead, for `time`
    /// (`m_fChanceToLook`)
    #[serde(default)]
    pub look: f32,
    #[serde(default)]
    pub look_wary: f32,
}

/// A place rats keep away from (`DisRatRepulsor`): within its radius no swarm goes, and (with
/// `m_bPreventDevouringRatSpawn`) Corvo's Devouring Swarm can't be summoned.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct RatRepulsor {
    pub position: [f32; 3],
    pub radius: f32,
    pub no_summon: bool,
}

/// A trap shot's explosion (`DisTweaks_Explosion`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct TrapBlast {
    /// metres: to characters (all, full), to Corvo (all, full)
    pub radius: f32,
    pub full: f32,
    pub player_radius: f32,
    pub player_full: f32,
    /// by difficulty
    pub damage: [f32; 4],
    pub effect: Option<u32>,
    pub sound: String,
    /// the AI's danger zone about it, before it goes off (m: its reach to characters x
    /// `m_fAIDangerRatio`)
    #[serde(default)]
    pub danger: f32,
}

/// A usable object (`DishonoredUsableObject` + `DisTweaks_UsableObject`): its moving part's
/// mesh and animations, and the stages each use moves it through (`m_Stages`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct UsableObj {
    pub name: String,
    pub npc_type: Option<u32>,
    /// its moving part as cooked in place (the bind pose), which the animated one replaces
    pub instance: Option<u32>,
    pub stages: Vec<UsableStage>,
    /// what it's called and its prompt (`m_pInteractableTweaks`)
    pub label: String,
    pub text: String,
    /// locked as the level starts (`m_bLocked`), and the keys that open it (`m_MatchingKeys`)
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub keys: Vec<String>,
    /// an audiograph player's card (`DisAudioLogPlayer.m_pAudioLog`, as
    /// `AbstractInv_Graphs.AG_..`), the sounds as it starts and stops (`m_pFlavorSounds`) and
    /// the card's sequence while it plays (`m_PlayingAnimName`)
    #[serde(default)]
    pub audiograph: String,
    #[serde(default)]
    pub flavor: Vec<String>,
    #[serde(default)]
    pub playing_anim: String,
    /// its words while locked, from its tweak: `focus_locked` (`m_FocusLockedMessage`: "This
    /// locker is locked"), `locked` (`m_LockedMessage`, used while locked), `unlock`
    /// (`m_UnlockInteractText`); and `focus`, a line under its prompt (`m_FocusMessage`: the
    /// circuitry's "Rewire Tools Remaining: `q")
    #[serde(default)]
    pub texts: std::collections::BTreeMap<String, String>,
    /// the actor its use drives (`m_pRemoteActorToDrive`: a valve's gate or bridge), in
    /// `kismet.actors` (animated: its `device`)
    #[serde(default)]
    pub remote: Option<u32>,
    /// not to be used with a thing in hand (`m_bUsableWhileCarryingSomething` off), nor while
    /// possessing someone (`m_bUsableWhilePossessing` off: Tower Return's audiograph panel)
    #[serde(default)]
    pub hands_free: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_host: bool,
    /// used as it is unlocked (`m_bUseUponUnlocking`)
    #[serde(default)]
    pub use_unlocked: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct UsableStage {
    pub name: String,
    /// the sequence that moves it into this stage
    pub anim: String,
    /// the prompt for this stage (`m_InteractTextOverride`)
    pub text: String,
    /// it can't be used again after this (`m_bDeactivateUsableWhenDone`)
    pub once: bool,
    /// held to use (`m_bHoldToUse`, its `m_HoldToUseData`)
    #[serde(default)]
    pub hold: Option<HoldUse>,
}

/// A stage used by holding [Use] (a valve, a wheel): its sequence, and the driven actor's, follow
/// the hold's progress.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct HoldUse {
    /// seconds to the end held, and back let go (`m_fTimeToFullyUse`, `m_fTimeToFullyRewind`)
    pub use_time: f32,
    pub rewind_time: f32,
    /// let go, it runs back (`m_bAutoRewind`); it never reaches its stage (`m_bNeverCompleteStage`)
    pub auto_rewind: bool,
    pub never_complete: bool,
    /// the driven actor's sequence (`m_RemoteActorAnimName`)
    pub remote_anim: String,
    /// its sounds (Wwise events): forward start, stop, resume, complete; reverse start, stop,
    /// complete; then the same seven at the driven actor (`m_pRemote...`); empty where none
    pub sounds: Vec<String>,
}

/// The levels' navigation meshes merged: vertices (Bevy space) and convex polygons.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NavMesh {
    pub verts: Vec<[f32; 3]>,
    pub polys: Vec<NavPoly>,
    /// the meshes riding movers (`ArkDynamicPylon`), the scripts join and part from the rest
    /// (`ArkSeqAct_ChangePylonConnection`): the pylon's actor, its polygons (from, to)
    #[serde(default)]
    pub dynamic: Vec<(String, u32, u32)>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NavPoly {
    pub verts: Vec<u32>,
    /// the polygons it opens onto: (polygon, the shared edge's two vertices)
    pub links: Vec<(u32, u32, u32)>,
}

/// A protective tune (`DisTweaks_Tune_Protection`): within one radius Corvo is disoriented,
/// within the other his powers fail; its start and stop sounds for each.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct TuneSource {
    pub position: [f32; 3],
    pub disorient: f32,
    pub inhibit: f32,
    pub sounds: [String; 4],
}

/// A tap or a fountain (`DisWaterSource` + `DisTweaks_WaterSource`): its prompt, and what its
/// use plays (the "Use" stage's sequence: the valve, the running water).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct WaterSource {
    pub name: String,
    /// the prompt's verb ("Drink")
    pub text: String,
    pub position: [f32; 3],
    /// (seconds, Wwise event)
    pub sounds: Vec<(f32, String)>,
    /// the water's stream: when, which system, where
    pub stream: Option<(f32, u32, [f32; 3])>,
    /// how long using it takes (the sequence)
    pub duration: f32,
}

/// A physics prop (`DishonoredMovable` + `DisTweaks_Movable`: a bottle, a chair, a pan) or a
/// breakable in the way (`DishonoredBreakableNavBlock`: a crate, boards), on its instance.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Movable {
    pub instance: u32,
    /// a whale oil tank (`DisWhaleOilBattery`): its actor, for its receptacle
    #[serde(default)]
    pub tank: Option<String>,
    /// what the prompt calls it
    pub name: String,
    /// Corvo can pick it up (`m_bInteractable`)
    pub interactable: bool,
    /// it stays put until broken (`m_bFixed`)
    pub fixed: bool,
    /// `m_WeightClass` (0 tiny, 1 small, 2 medium, 3 large) and the damage it does thrown
    pub weight: u8,
    pub damage: f32,
    /// `m_Health`, `m_DamageThreshold`; the impact speeds that hurt it, thrown and dropped (m/s)
    pub health: f32,
    pub threshold: f32,
    pub break_speed: f32,
    pub break_speed_drop: f32,
    /// ... and it hurts someone it is thrown at (m/s, `m_fMinSpeedToCauseDamage`)
    #[serde(default)]
    pub hurt_speed: f32,
    pub grab_sound: String,
    /// the surface it's made of (`m_pContactTypeOverride`: Glass, Wood, Metal...)
    pub surface: String,
    /// what happens when it breaks (its last `m_Steps`)
    pub breaks: Option<BreakStep>,
    /// all its steps, the break last (`m_Steps`: the plank cracked, then in pieces)
    #[serde(default)]
    pub steps: Vec<BreakStep>,
    /// what its knocks sound like, against the world and against a body (the contact system,
    /// `Dis_ContactSystem`, for its contact type)
    #[serde(default)]
    pub impacts: Vec<Impact>,
    /// the physics joints it hangs by (`RB_ConstraintActor`s: a PA speaker's): held where it
    /// is until the scripts destroy them
    #[serde(default)]
    pub joints: Vec<String>,
    /// a whale oil tank's charge (`DisTweaks_WhaleOilBattery`): what it holds full
    /// (`m_InitialNumberOfCharges`), and what a device it feeds spends killing someone
    /// (`m_PawnChargeCost`), an animal (`m_AmbientAnimalChargeCost`), on a watchtower's shot
    /// (`m_WatchtowerChargeCost`); and the delay before it sets off a tank by it
    /// (`m_fExplosionChainTimer`)
    #[serde(default)]
    pub charges: Option<[f32; 5]>,
    /// one of a pool the scripts' factories draw from (`scene.tank_pools`): hidden and still
    /// until made, put back when burst or missed
    #[serde(default)]
    pub pool: Option<u32>,
    /// its tweak and those it falls back on (`m_FallbackChainCooked`), as object paths: which
    /// of the aim assist's objects of interest it is (`movable_twk.Base.MoveableBase`...)
    #[serde(default)]
    pub tweaks: Vec<String>,
}

/// The whale oil tanks the scripts' actor factories make (Dunwall City Trials' Oil Drop:
/// `DisDLC05WhaleOilBattery` of a tank tweak): its tweak, its kind (`Normal`, `BendTime`,
/// `Health`, `Smoke`, `DarkVision`), and the pooled tanks, as movables and as the scripts'
/// actors.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct TankPool {
    pub tweak: String,
    pub kind: String,
    pub movables: Vec<u32>,
    pub actors: Vec<u32>,
}

/// One of the contact system's intersections (striker against struck): its sound (volume
/// scaled with the speed between two bounds), particle and AI noise.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Impact {
    /// what was struck (`Environment`, `Body`, `Env_Wood`...)
    pub against: String,
    pub sound: String,
    /// m/s: below `min_speed` at `min_volume`, full from `max_speed` (when it scales)
    pub min_speed: f32,
    pub max_speed: f32,
    pub min_volume: f32,
    pub scale_with_speed: bool,
    pub particle: Option<u32>,
    /// how far the AI hear it (m), and whether it alarms them
    pub noise: f32,
    pub threatening: bool,
    /// the least speed it's heard at (m/s: its noise's `m_VolumeSettings.m_fMinSpeed`)
    #[serde(default)]
    pub noise_min_speed: f32,
}

/// A movable's break (`DisUsableObjectBreakSteps` step).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct BreakStep {
    pub sound: String,
    /// how far the AI hear it (m) and whether it alarms them (`EAINoiseContext_Threatening`)
    pub noise: f32,
    pub threatening: bool,
    pub particle: Option<u32>,
    pub particle_offset: [f32; 3],
    /// the pieces it falls into: mesh, materials
    pub chunks: Vec<(u32, Vec<u32>)>,
    /// it bursts (`m_pExplosion`: a whale oil tank)
    #[serde(default)]
    pub blast: Option<TrapBlast>,
    /// taken once its health falls to this (`m_HealthThreshold`), and what it looks like from
    /// then on (`m_pStaticMesh`: cracked boards; none, as it was)
    #[serde(default)]
    pub threshold: f32,
    #[serde(default)]
    pub mesh: Option<(u32, Vec<u32>)>,
}

/// A door's keyhole (its mesh's `KeyHole` socket) as the closed door stands, and the view
/// through it.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Keyhole {
    /// the door (its instance, and its actor for the level scripts)
    pub instance: u32,
    pub actor: String,
    pub center: [f32; 3],
    /// through the door (either way)
    pub normal: [f32; 3],
    /// field of view (degrees, `m_fKeyHoleFOV`)
    pub fov: f32,
}

/// A hagfish (`DisFish` + `DisTweaks_Fish`): it roams the water around where it was put and
/// goes for whoever swims near, biting (`m_DamagePerHit` by difficulty, `m_fMinTimeBetweenBites`
/// apart); it eats the bodies in the water.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Fish {
    pub name: String,
    pub position: [f32; 3],
    pub yaw: f32,
    pub npc_type: Option<u32>,
    /// metres around its place, metres per second roaming and attacking
    pub roam: f32,
    pub speed: f32,
    pub attack_speed: f32,
    pub damage: [f32; 4],
    pub bite_interval: f32,
    /// how close to the eye it bites (m)
    pub bite_distance: f32,
    /// seconds to eat a body
    pub consume: f32,
    pub swim: String,
    pub bites: Vec<String>,
    pub eat: String,
    pub death: String,
    /// the blood of its meal (its eating clip's `DisNotify_PlayRatBiteEffect`): seconds in, the
    /// system, the socket it comes from
    #[serde(default)]
    pub eat_fx: Option<(f32, u32, String)>,
}

/// A river krust animation state's sequence (`RiverKrustAnimSequenceSpec`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct KrustAnim {
    pub name: String,
    pub rate: [f32; 2],
    /// latest random start (s)
    pub start: f32,
    pub looping: bool,
    pub restart: bool,
    pub blend: f32,
}

/// One layer of Dishonored's fog (`DisFog` / `DisFogComponent`), as the original full-screen
/// pass (`FDisFogPixelShader`) applies it: the part of the view ray inside the layer's height
/// band, beyond its near plane, ramps to its opacity at its far plane (through its LUT when it
/// has one); a sun layer only shows towards the sun.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct FogLayer {
    /// linear colour
    pub color: [f32; 3],
    pub opacity: f32,
    /// the height band (m)
    pub min_height: f32,
    pub max_height: f32,
    /// fogged distance where it starts and peaks (m)
    pub near: f32,
    pub far: f32,
    /// no fog on what's farther than this (view depth, m): the sky
    pub no_fog: f32,
    pub height_density: f32,
    /// a sun layer: its power (`SunPower`)
    pub sun: Option<f32>,
    /// the fog curve over [near, far] (`m_RawLut` / `FogLUT`), empty: linear
    pub lut: Vec<f32>,
    /// it thins as the eye comes up to its top, over this much below it (m, `bCustomTransition`'s
    /// `fCustomTransitionHeight`), and is gone above
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade: Option<f32>,
    pub interior: bool,
    pub enabled: bool,
    /// the level package it's in (`scene.levels`)
    pub level: u32,
}

// ---------------------------------------------------------------- meshes

#[derive(Debug, Clone, Default)]
pub struct MeshFile {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tangents: Vec<[f32; 4]>,
    pub uv0: Vec<[f32; 2]>,
    pub uv1: Vec<[f32; 2]>,
    pub colors: Vec<[u8; 4]>,
    pub indices: Vec<u32>,
    /// (first_index, index_count) per section
    pub sections: Vec<(u32, u32)>,
    /// Optional skinning data (indices into the owning skeleton).
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
}

const MESH_MAGIC: &[u8; 4] = b"DHM2";
const TEX_MAGIC: &[u8; 4] = b"DHT1";

fn put<T: bytemuck::Pod>(out: &mut Vec<u8>, v: &[T]) {
    out.extend_from_slice(&(v.len() as u32).to_le_bytes());
    out.extend_from_slice(bytemuck::cast_slice(v));
}

fn get<T: bytemuck::Pod + Copy>(d: &[u8], pos: &mut usize) -> Result<Vec<T>> {
    if *pos + 4 > d.len() {
        bail!("truncated");
    }
    let n = u32::from_le_bytes(d[*pos..*pos + 4].try_into().unwrap()) as usize;
    *pos += 4;
    let bytes = n * std::mem::size_of::<T>();
    if *pos + bytes > d.len() {
        bail!("truncated array");
    }
    let v: Vec<T> = bytemuck::pod_collect_to_vec(&d[*pos..*pos + bytes]);
    *pos += bytes;
    Ok(v)
}

/// A Lightmass volume lighting sample (UE3 `FVolumeLightingSample`) in Bevy space: the
/// incident lighting at a point as two directional lobes plus an ambient term (linear).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct VolumeSample {
    pub position: [f32; 3],
    pub radius: f32,
    pub indirect_dir: [f32; 3],
    pub shadowed: f32,
    pub indirect: [f32; 3],
    pub _pad0: f32,
    pub environment_dir: [f32; 3],
    pub _pad1: f32,
    pub environment: [f32; 3],
    pub _pad2: f32,
    pub ambient: [f32; 3],
    pub _pad3: f32,
}

const LVOL_MAGIC: &[u8; 4] = b"DHLV";

pub fn write_light_volume(path: &Path, samples: &[VolumeSample]) -> Result<()> {
    let mut out = Vec::new();
    out.extend_from_slice(LVOL_MAGIC);
    put(&mut out, samples);
    write_atomic(path, &out)
}

pub fn read_light_volume(path: &Path) -> Result<Vec<VolumeSample>> {
    let d = std::fs::read(path)?;
    if d.len() < 4 || &d[..4] != LVOL_MAGIC {
        bail!("bad light volume {}", path.display());
    }
    let mut p = 4;
    get(&d, &mut p)
}

impl MeshFile {
    pub fn write(&self, path: &Path) -> Result<()> {
        let mut out = Vec::new();
        out.extend_from_slice(MESH_MAGIC);
        put(&mut out, &self.positions);
        put(&mut out, &self.normals);
        put(&mut out, &self.tangents);
        put(&mut out, &self.uv0);
        put(&mut out, &self.uv1);
        put(&mut out, &self.colors);
        put(&mut out, &self.indices);
        let secs: Vec<[u32; 2]> = self.sections.iter().map(|s| [s.0, s.1]).collect();
        put(&mut out, &secs);
        if !self.joints.is_empty() {
            put(&mut out, &self.joints);
            put(&mut out, &self.weights);
        }
        write_atomic(path, &out)
    }

    pub fn read(path: &Path) -> Result<MeshFile> {
        let d = std::fs::read(path)?;
        if d.len() < 4 || &d[..4] != MESH_MAGIC {
            bail!("bad mesh file {}", path.display());
        }
        let mut p = 4;
        let positions = get(&d, &mut p)?;
        let normals = get(&d, &mut p)?;
        let tangents = get(&d, &mut p)?;
        let uv0 = get(&d, &mut p)?;
        let uv1 = get(&d, &mut p)?;
        let colors = get(&d, &mut p)?;
        let indices = get(&d, &mut p)?;
        let secs: Vec<[u32; 2]> = get(&d, &mut p)?;
        let (joints, weights) = if p < d.len() { (get(&d, &mut p)?, get(&d, &mut p)?) } else { (Vec::new(), Vec::new()) };
        Ok(MeshFile {
            joints,
            weights,
            positions,
            normals,
            tangents,
            uv0,
            uv1,
            colors,
            indices,
            sections: secs.into_iter().map(|s| (s[0], s[1])).collect(),
        })
    }
}

// ---------------------------------------------------------------- animations

/// Keyframes of one bone channel; frames without a key interpolate linearly.
#[derive(Debug, Clone, Default)]
pub struct KeyTrack<T> {
    /// Index into `AnimFile::bones`.
    pub bone: u16,
    pub frames: Vec<u16>,
    pub values: Vec<T>,
}

#[derive(Debug, Clone, Default)]
pub struct AnimClip {
    pub name: String,
    pub duration: f32,
    /// Frames per second.
    pub rate: f32,
    pub frames: u16,
    /// Displacement of the root bone over the clip (Bevy space, metres, mesh frame).
    /// The root's own keys are dropped: the game moves characters itself.
    pub root_motion: [f32; 3],
    /// Local bone rotations / translations in Bevy space.
    pub rotations: Vec<KeyTrack<[f32; 4]>>,
    pub translations: Vec<KeyTrack<[f32; 3]>>,
    /// sound notifies: (time in seconds, Wwise event name)
    pub sounds: Vec<(f32, String)>,
    /// each one's volume and pitch (`VolumeMultiplier`, `PitchMultiplier`: what the engine sets
    /// the event's game parameters `<event>v` and `<event>p` to); empty: all 1
    pub sound_mults: Vec<[f32; 2]>,
    /// the root bone's own path, which `rotations` and `translations` leave out: as theirs, in
    /// its parent's space (the mesh's), empty where it doesn't move
    pub root_rotation: KeyTrack<[f32; 4]>,
    pub root_translation: KeyTrack<[f32; 3]>,
}

/// The sequences of one AnimSet, bound to bone names.
#[derive(Debug, Clone, Default)]
pub struct AnimFile {
    pub bones: Vec<String>,
    pub clips: Vec<AnimClip>,
}

const ANIM_MAGIC: &[u8; 4] = b"DHA3";
/// (before the sounds' multipliers and the roots' paths)
const ANIM_MAGIC_2: &[u8; 4] = b"DHA2";

fn put_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    out.extend_from_slice(&(b.len().min(u16::MAX as usize) as u16).to_le_bytes());
    out.extend_from_slice(&b[..b.len().min(u16::MAX as usize)]);
}

fn get_str(d: &[u8], p: &mut usize) -> Result<String> {
    let n = get_pod::<u16>(d, p)? as usize;
    let Some(b) = d.get(*p..*p + n) else { bail!("truncated string") };
    *p += n;
    Ok(String::from_utf8_lossy(b).into_owned())
}

fn get_pod<T: bytemuck::Pod>(d: &[u8], p: &mut usize) -> Result<T> {
    let n = std::mem::size_of::<T>();
    let Some(b) = d.get(*p..*p + n) else { bail!("truncated") };
    *p += n;
    Ok(bytemuck::pod_read_unaligned(b))
}

impl AnimFile {
    pub fn write(&self, path: &Path) -> Result<()> {
        let mut out = Vec::new();
        out.extend_from_slice(ANIM_MAGIC);
        out.extend_from_slice(&(self.bones.len() as u16).to_le_bytes());
        for b in &self.bones {
            put_str(&mut out, b);
        }
        out.extend_from_slice(&(self.clips.len() as u32).to_le_bytes());
        for c in &self.clips {
            put_str(&mut out, &c.name);
            for v in [c.duration, c.rate, c.root_motion[0], c.root_motion[1], c.root_motion[2]] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&c.frames.to_le_bytes());
            out.extend_from_slice(&(c.rotations.len() as u16).to_le_bytes());
            for t in &c.rotations {
                out.extend_from_slice(&t.bone.to_le_bytes());
                out.extend_from_slice(&(t.frames.len() as u16).to_le_bytes());
                out.extend_from_slice(bytemuck::cast_slice(&t.frames));
                // unit quaternions as 16-bit signed normalized
                for q in &t.values {
                    for x in q {
                        out.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
                    }
                }
            }
            out.extend_from_slice(&(c.translations.len() as u16).to_le_bytes());
            for t in &c.translations {
                out.extend_from_slice(&t.bone.to_le_bytes());
                out.extend_from_slice(&(t.frames.len() as u16).to_le_bytes());
                out.extend_from_slice(bytemuck::cast_slice(&t.frames));
                out.extend_from_slice(bytemuck::cast_slice(&t.values));
            }
            out.extend_from_slice(&(c.sounds.len() as u16).to_le_bytes());
            for (i, (t, e)) in c.sounds.iter().enumerate() {
                out.extend_from_slice(&t.to_le_bytes());
                put_str(&mut out, e);
                for v in c.sound_mults.get(i).copied().unwrap_or([1.0; 2]) {
                    out.extend_from_slice(&v.to_le_bytes());
                }
            }
            out.extend_from_slice(&(c.root_rotation.frames.len() as u16).to_le_bytes());
            out.extend_from_slice(bytemuck::cast_slice(&c.root_rotation.frames));
            out.extend_from_slice(bytemuck::cast_slice(&c.root_rotation.values));
            out.extend_from_slice(&(c.root_translation.frames.len() as u16).to_le_bytes());
            out.extend_from_slice(bytemuck::cast_slice(&c.root_translation.frames));
            out.extend_from_slice(bytemuck::cast_slice(&c.root_translation.values));
        }
        write_atomic(path, &out)
    }

    pub fn read(path: &Path) -> Result<AnimFile> {
        let d = std::fs::read(path)?;
        if d.len() < 4 || (&d[..4] != ANIM_MAGIC && &d[..4] != ANIM_MAGIC_2) {
            bail!("bad anim file {}", path.display());
        }
        let full = &d[..4] == ANIM_MAGIC;
        let mut p = 4;
        let nb = get_pod::<u16>(&d, &mut p)? as usize;
        let mut bones = Vec::with_capacity(nb);
        for _ in 0..nb {
            bones.push(get_str(&d, &mut p)?);
        }
        let nc = get_pod::<u32>(&d, &mut p)? as usize;
        let mut clips = Vec::with_capacity(nc);
        for _ in 0..nc {
            let name = get_str(&d, &mut p)?;
            let mut f = [0f32; 5];
            for v in f.iter_mut() {
                *v = get_pod(&d, &mut p)?;
            }
            let frames = get_pod::<u16>(&d, &mut p)?;
            let mut c = AnimClip { name, duration: f[0], rate: f[1], frames, root_motion: [f[2], f[3], f[4]], ..Default::default() };
            let nr = get_pod::<u16>(&d, &mut p)?;
            for _ in 0..nr {
                let bone = get_pod::<u16>(&d, &mut p)?;
                let n = get_pod::<u16>(&d, &mut p)? as usize;
                let mut t = KeyTrack { bone, frames: Vec::with_capacity(n), values: Vec::with_capacity(n) };
                for _ in 0..n {
                    t.frames.push(get_pod(&d, &mut p)?);
                }
                for _ in 0..n {
                    let q: [i16; 4] = get_pod(&d, &mut p)?;
                    t.values.push(q.map(|x| x as f32 / 32767.0));
                }
                c.rotations.push(t);
            }
            let nt = get_pod::<u16>(&d, &mut p)?;
            for _ in 0..nt {
                let bone = get_pod::<u16>(&d, &mut p)?;
                let n = get_pod::<u16>(&d, &mut p)? as usize;
                let mut t = KeyTrack { bone, frames: Vec::with_capacity(n), values: Vec::with_capacity(n) };
                for _ in 0..n {
                    t.frames.push(get_pod(&d, &mut p)?);
                }
                for _ in 0..n {
                    t.values.push(get_pod(&d, &mut p)?);
                }
                c.translations.push(t);
            }
            let ns = get_pod::<u16>(&d, &mut p)?;
            for _ in 0..ns {
                let t: f32 = get_pod(&d, &mut p)?;
                c.sounds.push((t, get_str(&d, &mut p)?));
                if full {
                    c.sound_mults.push(get_pod(&d, &mut p)?);
                }
            }
            if full {
                let n = get_pod::<u16>(&d, &mut p)? as usize;
                c.root_rotation.frames = (0..n).map(|_| get_pod(&d, &mut p)).collect::<Result<_>>()?;
                c.root_rotation.values = (0..n).map(|_| get_pod(&d, &mut p)).collect::<Result<_>>()?;
                let n = get_pod::<u16>(&d, &mut p)? as usize;
                c.root_translation.frames = (0..n).map(|_| get_pod(&d, &mut p)).collect::<Result<_>>()?;
                c.root_translation.values = (0..n).map(|_| get_pod(&d, &mut p)).collect::<Result<_>>()?;
            }
            clips.push(c);
        }
        Ok(AnimFile { bones, clips })
    }
}

// ---------------------------------------------------------------- textures

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum TexFormat {
    Bc1 = 0,
    Bc2 = 1,
    Bc3 = 2,
    Bc5 = 3,
    Rgba8 = 4,
    R8 = 5,
    Rg8 = 6,
    /// Single channel block compression (shadow factor pages).
    Bc4 = 7,
}

impl TexFormat {
    pub fn from_u32(v: u32) -> Option<TexFormat> {
        Some(match v {
            0 => TexFormat::Bc1,
            1 => TexFormat::Bc2,
            2 => TexFormat::Bc3,
            3 => TexFormat::Bc5,
            4 => TexFormat::Rgba8,
            5 => TexFormat::R8,
            6 => TexFormat::Rg8,
            7 => TexFormat::Bc4,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub struct TexFile {
    pub format: TexFormat,
    pub width: u32,
    pub height: u32,
    pub srgb: bool,
    pub clamp: bool,
    /// All mip levels concatenated, largest first.
    pub mips: Vec<Vec<u8>>,
}

impl TexFile {
    pub fn write(&self, path: &Path) -> Result<()> {
        let mut out = Vec::new();
        out.extend_from_slice(TEX_MAGIC);
        for v in [
            self.format as u32,
            self.width,
            self.height,
            self.mips.len() as u32,
            self.srgb as u32,
            self.clamp as u32,
        ] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for m in &self.mips {
            out.extend_from_slice(&(m.len() as u32).to_le_bytes());
            out.extend_from_slice(m);
        }
        write_atomic(path, &out)
    }

    pub fn read(path: &Path) -> Result<TexFile> {
        let d = std::fs::read(path)?;
        if d.len() < 28 || &d[..4] != TEX_MAGIC {
            bail!("bad texture file {}", path.display());
        }
        let u = |i: usize| u32::from_le_bytes(d[4 + i * 4..8 + i * 4].try_into().unwrap());
        let format = TexFormat::from_u32(u(0)).ok_or_else(|| anyhow::anyhow!("bad tex format"))?;
        let (width, height, nmips, srgb, clamp) = (u(1), u(2), u(3), u(4) != 0, u(5) != 0);
        let mut p = 28;
        let mut mips = Vec::new();
        for _ in 0..nmips {
            if p + 4 > d.len() {
                bail!("truncated texture");
            }
            let n = u32::from_le_bytes(d[p..p + 4].try_into().unwrap()) as usize;
            p += 4;
            if p + n > d.len() {
                bail!("truncated texture mip");
            }
            mips.push(d[p..p + n].to_vec());
            p += n;
        }
        Ok(TexFile { format, width, height, srgb, clamp, mips })
    }
}

pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Turn an object path into a safe relative file name.
pub fn sanitize(path: &str) -> String {
    path.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' { c } else { '_' })
        .collect::<String>()
        .to_ascii_lowercase()
}

/// A tutorial note (`DisTutorialNoteContent`): its `EDisTutorialNote` name (`DTN_Stealth`), its
/// own name (its texts `t_tuto_<name>_title`, `_0`.., its page in the note movie's tutorial
/// clip) and its pictures' package (`UI_Tuto_Stealth`: `tuto_stealth_0`..).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct TutorialNote {
    pub id: String,
    pub name: String,
    pub image: String,
}

/// An audiograph (`DisAbstractItemAudioLog`): its card's name and words, and the recording it
/// plays (its speaker's `Dlg_AudioGraphs` tree: the `DisConv_Hook_PlayAudioLog` link of its
/// `m_AudioLogName`, its blurbs' Wwise events and words).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Audiograph {
    pub log: String,
    pub title: String,
    pub description: String,
    pub lines: Vec<(String, String)>,
}

/// A player other than Corvo (Daud: `DisDLC06GameInfo.m_CampaignPawnTweak`,
/// `DLC06_Twk_Player_Daud_Release`), played on the maps whose names start with one of `maps`:
/// his powers (stored under the names of Corvo's they play as), passives, attributes, pawn
/// tweaks, start loadouts, mission statistics screens and faction.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct PlayerProfile {
    pub name: String,
    pub maps: Vec<String>,
    pub actives: Vec<ActivePowerDef>,
    pub passives: Vec<PassivePowerDef>,
    pub attributes: std::collections::BTreeMap<String, [f32; 4]>,
    pub pawn: std::collections::BTreeMap<String, f32>,
    pub loadouts: Vec<LoadoutDef>,
    pub mission_stats: Vec<MissionStatsDef>,
    pub power_aliases: Vec<(String, String)>,
    pub faction: String,
    /// his interface's strings over Corvo's (the DLC's HUD tweak: `HUD.m_InteractionTexts[23]`
    /// "End Void Gaze")
    #[serde(default)]
    pub texts: std::collections::BTreeMap<String, String>,
    /// his chaos (Daud's own deeds and levels)
    #[serde(default)]
    pub darkness: DarknessDef,
    /// his own bone charms (`m_pCharmListTweaks`: Daud's "Bird of Prey", "Void Surge"...), and
    /// The Brigmore Witches' corrupted ones after them (`m_pCrackedCharmListTweaks`); none:
    /// Corvo's
    #[serde(default)]
    pub charms: Vec<CharmDef>,
}

/// Chaos, the game's "darkness" (`DisDarknessManager`, from the player's pawn tweak): a score
/// the deeds raise, read as a level (`m_DarknessLevels`: the most of whose steps the score
/// reaches). The rules are those roshan's r614/blink research decoded.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct DarknessDef {
    pub levels: Vec<i32>,
    pub deeds: Vec<DeedDef>,
}

/// A deed (`m_Deeds`): each `threshold` of a statistic (`ePlayerStat_NumKills` of the victims
/// whose tweak lineage holds `tweak` and none of `excluded`, `..NumAlarmsTriggered`,
/// `..NumCorpsesDiscovered`) adds `value` to the score.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct DeedDef {
    pub stat: String,
    pub threshold: i32,
    pub value: i32,
    /// object names (`Pwn_Civ_Base`); empty: anyone
    pub tweak: String,
    pub excluded: Vec<String>,
}

/// Is a faction the player's: Corvo's (`Faction_Corvo_Default`) or Daud's
/// (`DLC06_Fctn_Daud_Default`)?
pub fn is_player_faction(name: &str) -> bool {
    let n = name.rsplit('.').next().unwrap_or(name).to_ascii_lowercase();
    n.contains("faction_corvo") || n.contains("fctn_daud")
}

/// A character burning (`ImmolationParams`): the room the others give it (`m_fAvoidanceRadius`,
/// m), the noise it makes every `noise_period` seconds (`m_NoiseLoudness`, `m_NoiseContext`), and the
/// harm to those within `damage_radius` (m) every `damage_period` (`m_fDamage`: none in the shipped
/// tweaks).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Immolation {
    pub avoid: f32,
    pub noise_period: f32,
    pub loudness: String,
    pub context: String,
    pub damage: f32,
    pub damage_period: f32,
    pub damage_radius: f32,
}

/// Campaign-wide game data from the original tweaks: powers, the player's attributes,
/// bone charms, upgrades and the craftsman's store (`cache/game/gamedata.json`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct GameData {
    /// the other players (Daud in The Knife of Dunwall), each with the maps they play
    #[serde(default)]
    pub profiles: Vec<PlayerProfile>,
    /// the powers' names in the player's own data and the powers they are played as
    /// ("Transversal" -> "Blink"): the profile's
    #[serde(default)]
    pub power_aliases: Vec<(String, String)>,
    /// how far the AI hear each `EAINoiseLoudness`, metres (`DefaultAI.ini`'s
    /// `[DisAINoiseManager] m_LoudnessDistanceArray`, by the enum's order)
    #[serde(default)]
    pub noise_loudness: std::collections::BTreeMap<String, f32>,
    /// a character set on fire (an incendiary bolt's, a thug's bottle's `m_ImmolationParams`)
    #[serde(default)]
    pub immolation: Immolation,
    /// the Dunwall City Trials' challenges (`DisDLC05GameInfo.m_Challenges`)
    #[serde(default)]
    pub challenges: Vec<ChallengeDef>,
    /// how the barks share the air (`DisConvGlobalMan`)
    #[serde(default)]
    pub bark_rules: BarkRules,
    /// how far each of Corvo's items turns his arm against the view's pitch, by its tweak
    /// (`Twk_Inv_SwordCorvo`): its `m_ArmPitch_OffsetKeys` (view pitch, the arm's difference;
    /// degrees)
    #[serde(default)]
    pub arm_pitch: std::collections::BTreeMap<String, Vec<[f32; 2]>>,
    /// and the pieces of its gallery (`m_Gallery`)
    #[serde(default)]
    pub gallery: Vec<GalleryItemDef>,
    /// the player statistics the achievements read (`DisTweaks_PlayerStats.m_StatInfos`), and the
    /// achievements (`m_Achievements`, by `EAchievement`)
    #[serde(default)]
    pub stat_infos: Vec<StatInfoDef>,
    /// the characters the statistics count as civilians (`Twk_PlayerStats.m_CivilianNPCInfo`):
    /// those whose pawn tweaks come down from one of these, and from none of the excluded
    #[serde(default)]
    pub civilian_npcs: NpcTypeSet,
    #[serde(default)]
    pub achievements: Vec<AchievementDef>,
    pub actives: Vec<ActivePowerDef>,
    pub passives: Vec<PassivePowerDef>,
    /// player attributes (`m_HealthMax` -> `HealthMax`): easy, normal, hard, very hard
    pub attributes: std::collections::BTreeMap<String, [f32; 4]>,
    /// the player pawn's numeric tweaks (elixir values, jump impulse...)
    pub pawn: std::collections::BTreeMap<String, f32>,
    /// the pistol's and crossbow's aim assist (`DisTweaks_ProjectileAttack`)
    #[serde(default)]
    pub aim_assist: Vec<AimAssist>,
    /// the grading the menus that pause the game put over it (`DisGlobalUIManager`'s
    /// `m_pBlurTweaks`, `UI_Blur`: its `m_Parameters` flattened, `m_fFadeInTime`...)
    #[serde(default)]
    pub ui_blur: std::collections::BTreeMap<String, f32>,
    pub charms: Vec<CharmDef>,
    pub upgrades: Vec<UpgradeDef>,
    pub stores: Vec<StoreDef>,
    /// how long a possession lasts at power level 1 / 2: animals, humans (0: not possible)
    pub possess_animal: [f32; 2],
    pub possess_human: [f32; 2],
    /// the user interface's strings (`Localization/INT/DishonoredGame.int`):
    /// "DisGFxMoviePlayerJournal_Texts.t_Blink" -> "Blink"
    #[serde(default)]
    pub texts: std::collections::BTreeMap<String, String>,
    /// loading screen hints by set ("Prison", "Overseer"...)
    #[serde(default)]
    pub hints: std::collections::BTreeMap<String, Vec<String>>,
    /// location names of the maps ("L_Streets1_P" -> "Distillery District")
    #[serde(default)]
    pub map_names: std::collections::BTreeMap<String, String>,
    /// The Heart's whispers (`Dlg_HeartGadget`)
    #[serde(default)]
    pub heart: ConvGraph,
    /// The end-of-mission screens (`Twk_MissionStats.*`), by tweak name
    #[serde(default)]
    pub mission_stats: Vec<MissionStatsDef>,
    /// the pad's rumbles (`ForceFeedbackWaveform`), by what plays them: `power.<name>.<level>`
    /// (`m_RumbleAndShake`), `heart.beat.<n>` (`m_Heartbeats`), `heart.unequipped`,
    /// `player.disabled_power` (`m_pDisabledPowerForceFeedback`), `wheel.select` (the power
    /// wheel's `m_pSelectionForceFeedback`), `contact.<striker>.<struck>`
    /// with `.striker`, `.struck` or `.radius` (`DisContactSub_Rumble`; its radius in
    /// `rumble_radius`)
    #[serde(default)]
    pub rumbles: std::collections::BTreeMap<String, Vec<RumbleSample>>,
    #[serde(default)]
    pub rumble_radius: std::collections::BTreeMap<String, f32>,
    /// Corvo's clips' rumbles (`AnimNotify_Rumble`)
    #[serde(default)]
    pub anim_rumbles: Vec<AnimRumble>,
    /// What Corvo carries when a mission starts on its own (`Twk_PlayerLoadouts.*`)
    #[serde(default)]
    pub loadouts: Vec<LoadoutDef>,
    /// The campaign's missions and their maps (`DefaultGame.ini` `m_MissionsGame`), and the
    /// chaos level at which each mission counts as high chaos (`m_MissionChaosThreshold`)
    #[serde(default)]
    pub missions: Vec<(i32, Vec<String>)>,
    #[serde(default)]
    pub chaos_thresholds: Vec<i32>,
    /// Corvo's chaos: its deeds and levels
    #[serde(default)]
    pub darkness: DarknessDef,
    /// The chapters (`Twk_ChapterInfoList`) by tag: the journal's mission page
    #[serde(default)]
    pub chapters: Vec<ChapterDef>,
    /// Abstract items (notes, mission clues, valuables...) by `Group.Name`: name and text
    /// (`Localization/INT/*.int`)
    #[serde(default)]
    pub abstract_items: std::collections::BTreeMap<String, (String, String)>,
    /// The tutorial notes, by `EDisTutorialNote` (`DisGFxMoviePlayerNote`'s `m_TutorialNotes`)
    #[serde(default)]
    pub tutorial_notes: Vec<TutorialNote>,
    /// the abstract items that bring a tutorial note (`DisAbstractItem`'s `m_TutorialNote`: the
    /// blueprints', the rewire tool's), by their object's name
    #[serde(default)]
    pub item_tutorials: std::collections::BTreeMap<String, String>,
    /// where the journal shows each abstract item (`m_JournalDisplaySection`: `DJIS_Mission`,
    /// `DJIS_Note`, `DJIS_None`...) and its picture (`m_JournalIconName`), by the same keys
    #[serde(default)]
    pub journal_items: std::collections::BTreeMap<String, (String, String)>,
    /// the audiographs, by their item (`AbstractInv_Graphs.AG_Pub01a_Havelock`)
    #[serde(default)]
    pub audiographs: std::collections::BTreeMap<String, Audiograph>,
    /// characters' names (a pawn tweak's `DisTweaks_InteractableInterface.m_Name`), by pawn
    /// object name: "Twk_Pawn_AntonSokolov" -> "Anton Sokolov"
    #[serde(default)]
    pub pawn_names: std::collections::BTreeMap<String, String>,
    /// The post-process graph's material nodes that override the grading while they run
    /// (`ArkPpNodeMaterial::m_bOverrideUberPp`), by effect name ("BendTimeVectors",
    /// "BlinkVectors2"...): their `m_UberParameters`, flattened
    #[serde(default)]
    pub post_nodes: std::collections::BTreeMap<String, std::collections::BTreeMap<String, f32>>,
}

/// A time-varying material parameter (`ScalarParameterValues[].ParameterValueCurve`): its
/// value before it plays and its keys (seconds, value; linear).
/// A set of characters by their pawn tweaks (`NPCTypeInfo`): those whose tweaks' lineage holds
/// one of `tweaks` (by name: "Pwn_Civ_Base") and none of `excluded`.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct NpcTypeSet {
    pub tweaks: Vec<String>,
    pub excluded: Vec<String>,
}

impl NpcTypeSet {
    /// Whether a character of this lineage (its tweaks' names, its own first) is in the set.
    pub fn holds(&self, lineage: &[String]) -> bool {
        let has = |n: &String| lineage.iter().any(|l| l.eq_ignore_ascii_case(n));
        self.tweaks.iter().any(has) && !self.excluded.iter().any(has)
    }
}

/// What a player statistic counts (`DisTweaks_PlayerStats.m_StatInfos`): its statistic
/// (`ePlayerStat_NumKills`...), its label, the blows' damage types it counts (none: any), the
/// characters it counts only, and those it leaves out (pawn tweaks: the Prison's assassins).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct StatInfoDef {
    pub stat: String,
    pub text: String,
    pub damage_types: Vec<String>,
    pub tweaks: Vec<String>,
    pub excluded: Vec<String>,
}

/// An achievement (`m_Achievements[EAchievement]`): judged when the scripts say
/// (`m_bEvaluatedAtKismet`: `DisSeqAct_EvalAchievement`) or as the statistics change; its
/// conditions, all to hold: a statistic (`stat_infos` index), the comparison
/// (`eValueInequality_GreaterThan`...), the threshold.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct AchievementDef {
    pub name: String,
    pub kismet: bool,
    pub evals: Vec<(u32, String, f32)>,
    /// each condition's streak (`m_fStreakValue`, `m_fStreakTime`): the statistic must rise by
    /// so much within so many seconds (six kills in one, thirty metres in one); 0 none
    #[serde(default)]
    pub streaks: Vec<[f32; 2]>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct PostCurve {
    pub param: String,
    pub default: f32,
    pub keys: Vec<[f32; 2]>,
}

impl PostCurve {
    /// The value at `t` seconds (held before the first key and after the last).
    pub fn at(&self, t: f32) -> f32 {
        let Some(first) = self.keys.first() else { return self.default };
        if t <= first[0] {
            return first[1];
        }
        for w in self.keys.windows(2) {
            let (a, b) = (w[0], w[1]);
            if t <= b[0] {
                let k = if b[0] > a[0] { (t - a[0]) / (b[0] - a[0]) } else { 1.0 };
                return a[1] + (b[1] - a[1]) * k;
            }
        }
        self.keys.last().map(|k| k[1]).unwrap_or(self.default)
    }

    /// When its last key is.
    pub fn end(&self) -> f32 {
        self.keys.last().map(|k| k[0]).unwrap_or(0.0)
    }
}

/// An effect a first-person clip starts: clip, seconds in, the arms' socket, particle system
/// (`scene.particle_systems`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ArmFx {
    pub clip: String,
    pub time: f32,
    pub socket: String,
    pub system: u32,
}

/// A stretch of one of Corvo's clips in slow motion (`DisNotify_BendTime_Ranged`: a finisher's
/// slow motion; `DisNotify_AdrenalineBendTime_Ranged`: a Blood Thirst kill's): from `time` for
/// `duration` seconds of the clip, his and the world's time scales, eased in and out.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ArmBend {
    pub clip: String,
    pub time: f32,
    pub duration: f32,
    pub player: f32,
    pub world: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub adrenaline: bool,
}

/// A clip's limb severed: when, the bone it breaks at, the push it gives the limb (unreal
/// units, along the bone: `eDisSeverLimbImpulse_SeverBoneX`) and whether the body falls limp.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct NpcSever {
    pub clip: String,
    pub time: f32,
    pub bone: String,
    pub impulse: f32,
    pub ragdoll: bool,
}

/// Severed limbs: each break bone's blood when severed (socket, particle system, attached),
/// and the blood on the lens near it (particle system, reach m, chance).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct SeveredLimbs {
    pub limbs: Vec<SeveredLimb>,
    pub lens: Option<(u32, f32, f32)>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct SeveredLimb {
    pub bone: String,
    pub effects: Vec<(String, u32, bool)>,
    /// as rats eat it (`m_bUseWhenEaten`: the rat gibs)
    #[serde(default)]
    pub eaten: Vec<(String, u32, bool)>,
}

/// The contact system's sword against a body.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct BladeBlood {
    pub system: u32,
    pub lens: Option<(u32, f32, f32)>,
}

/// A chapter of the story (`DisTweaks_ChapterInfo`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ChapterDef {
    pub tag: String,
    pub title: String,
    pub description: String,
    /// the targets: name and portrait (`cache/ui/portraits/<name>.png`)
    pub targets: Vec<(String, String)>,
}

/// A rumble's sample (`ForceFeedbackWaveform.Samples`): the left (large) and right (small)
/// motors' amplitudes (0-100) and their shapes over it (`EWaveformFunction`: 0 constant, 1
/// rising, 2 falling, 3 sine 0-90, 4 sine 90-180, 5 sine 0-180, 6 noise), its length (s).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct RumbleSample {
    pub left: u8,
    pub right: u8,
    pub left_fn: u8,
    pub right_fn: u8,
    pub duration: f32,
}

/// A rumble one of Corvo's clips plays (`AnimNotify_Rumble`): its set and clip, when.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct AnimRumble {
    pub set: String,
    pub clip: String,
    pub time: f32,
    pub wave: Vec<RumbleSample>,
}

/// A mission statistics screen (`DisTweaks_MissionStats`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct MissionStatsDef {
    pub name: String,
    pub mission: i32,
    /// its own picture behind the statistics (`m_BackgroundImagePath`: the story packs',
    /// `UI_MSBg_Intro_DLC07.MissionStatsDLC07_Intro`; the game's are the movie's by mission)
    #[serde(default)]
    pub background: String,
    pub stats: Vec<MissionStatRow>,
    /// story outcomes shown when their flag has the value: (description, flag, value)
    pub summary: Vec<(String, String, bool)>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct MissionStatRow {
    pub description: String,
    /// `ePlayerStat_HostileKill`...
    pub stat: String,
    /// shown as the sum with this one
    pub add: Option<String>,
    /// a checkbox: ticked when the value is zero (or non-zero with `nonzero`)
    pub checkbox: bool,
    pub nonzero: bool,
    /// how many there are to find in the mission (`m_MissionStatsMaxValues`; 0: no limit shown)
    #[serde(default)]
    pub max: u32,
}

/// A mission start loadout (`DisTweaks_PlayerLoadout`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct LoadoutDef {
    pub name: String,
    /// inventory items (tweak names)
    pub items: Vec<String>,
    /// abstract items (runes, coins, blueprints) and how many
    pub abstract_items: Vec<(String, u32)>,
    pub powers: Vec<(String, u8)>,
    pub upgrades: Vec<String>,
    /// ammunition by type (`eDisAmmoType`: `Arrow` 5, `Arrow_Sleep` 2...) and elixirs
    /// (health, mana)
    #[serde(default)]
    pub ammo: Vec<(String, u32)>,
    #[serde(default)]
    pub elixirs: Option<[u32; 2]>,
}

/// A dialogue graph (`DisDialogTree`): hooks lead through branches and conditions to the
/// lines spoken.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ConvGraph {
    pub nodes: Vec<ConvNode>,
    /// hook (`HEART_TARGET_WHISPER`) -> node
    pub hooks: std::collections::BTreeMap<String, u32>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ConvNode {
    /// `Blurb`, `SequentialBranch`, `RandomBranch`, `SpeakerInStoryGroup`, `CheckStoryFlag`
    pub class: String,
    /// the nodes it leads to (-1: nothing)
    pub outputs: Vec<i32>,
    /// random branches' weights
    #[serde(default)]
    pub weights: Vec<f32>,
    /// sequential branches start again after the last
    #[serde(default)]
    pub looping: bool,
    /// story groups of a speaker condition, one per output (exact match?)
    #[serde(default)]
    pub groups: Vec<(String, bool)>,
    /// a story flag condition (GUID as the level scripts write it)
    #[serde(default)]
    pub flag: String,
    #[serde(default)]
    pub label: String,
    /// a line: subtitle and Wwise event
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub event: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ActivePowerDef {
    /// `Blink`, `DarkVision`, `BendTime`, `Windblast`, `Possess`, `DevouringSwarm`
    pub name: String,
    /// mana per use (percent of the base bar)
    pub mana: f32,
    /// runes to acquire level 1 / level 2
    pub runes: [u32; 2],
    /// each level's settings (`m_HorizDistance`, `m_TimeDuration`...; nested as `a.b`)
    pub levels: Vec<std::collections::BTreeMap<String, f32>>,
    /// Wwise events of each level (`m_pBlinkSoundEvent` -> event name)
    pub level_sounds: Vec<std::collections::BTreeMap<String, String>>,
    /// level-independent settings
    pub params: std::collections::BTreeMap<String, f32>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct PassivePowerDef {
    /// `Vitality`, `BloodThirsty`, `ShadowKill`, `Celerity`
    pub name: String,
    /// level 0 is "not owned"; 1 and 2 the acquired levels
    pub levels: Vec<PassiveLevel>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct PassiveLevel {
    pub runes: u32,
    pub mods: Vec<AttrMod>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct AttrMod {
    /// `HealthMax` (the `Attribute_` prefix dropped)
    pub attribute: String,
    /// `AddVal`, `SetVal` or `AddBasePercent`
    pub op: String,
    pub value: f32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct CharmDef {
    pub attribute: String,
    /// (name, description, value) of each strength
    pub levels: Vec<(String, String, f32)>,
    /// a corrupted charm (The Brigmore Witches: `DisDLC07Tweaks_WhaleBoneCharmCrackedList`): its
    /// benefit and its penalty, each attribute's change (attribute, `SetVal` / `AddVal` /
    /// `AddBasePercent`, value)
    #[serde(default)]
    pub corrupted: bool,
    #[serde(default)]
    pub mods: Vec<(String, String, f32)>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct UpgradeDef {
    /// `Twk_Upgrade_Armor`
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub attributes: Vec<(String, f32)>,
    /// upgrades this one replaces
    pub replaces: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct StoreDef {
    /// `Twk_Store_Craftsman`
    pub id: String,
    pub sections: Vec<String>,
    pub items: Vec<StoreItem>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct StoreItem {
    pub name: String,
    pub description: String,
    pub icon: String,
    pub section: i32,
    pub coins: u32,
    /// what it gives: an upgrade id or a pickup tweak (`SleepDart_Ammo_twk`)
    pub item: String,
    /// what must be owned first (upgrade ids, blueprints, items)
    pub requires: Vec<String>,
    /// how many it gives (ammunition, elixirs)
    #[serde(default)]
    pub quantity: u32,
    /// the story flag it is offered under (`m_StoryReq`: the flag, the value wanted), and the
    /// one it sets once bought (`m_StoryOnPurchase`: Daud's favors), as the scripts key them
    #[serde(default)]
    pub story_req: Option<(String, bool)>,
    #[serde(default)]
    pub story_set: Option<(String, bool)>,
    /// the output of the store's script op raised once it is bought (`m_OutputLinkOnPurchase`:
    /// "Brandy", "Optical Diagram", Daud's "Favor_SafeCode")
    #[serde(default)]
    pub output: String,
}

/// A security device of a map (and what powers it).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Security {
    /// `WallOfLight`, `ArcPylon`, `WatchTower`, `AlarmBell`, `Receptacle`, `Battery`
    pub kind: String,
    pub actor: String,
    pub position: [f32; 3],
    pub yaw: f32,
    /// devices: the receptacle powering them (actor name)
    #[serde(default)]
    pub receptacle: String,
    /// receptacles: the tank in them (actor name)
    #[serde(default)]
    pub battery: String,
    /// detection cylinder (metres): base, radius, height
    #[serde(default)]
    pub detect_at: [f32; 3],
    #[serde(default)]
    pub radius: f32,
    #[serde(default)]
    pub height: f32,
    #[serde(default)]
    pub damage: f32,
    /// factions it spares (`Faction_Guard_Default`...)
    #[serde(default)]
    pub friendly: Vec<String>,
    /// Wwise events by tweak property (`m_pStartFireSound`...)
    #[serde(default)]
    pub sounds: std::collections::BTreeMap<String, String>,
    /// numbers of its tweak (`m_fChargeDuration`...)
    #[serde(default)]
    pub params: std::collections::BTreeMap<String, f32>,
    /// alarm bells: the spawners its ringing calls in (scene indices)
    #[serde(default)]
    pub spawners: Vec<String>,
    /// walls of light: the eye above (`DisDetectionEye`, actor name) and its looks
    /// (`DisTweaks_DetectionEye`): neutral, a threat seen, a friend seen, unpowered
    #[serde(default)]
    pub eye: String,
    #[serde(default)]
    pub eye_materials: [u32; 4],
    /// watch towers: the turning head's skeleton (`scene.skeletons`: `Tower_Jnt`, `Light_Jnt`,
    /// `Arrow_Socket`) and where it stands (Bevy-space matrix of its mesh component)
    #[serde(default)]
    pub skeleton: Option<u32>,
    #[serde(default)]
    pub rig: Option<[f32; 16]>,
    /// the searchlight's beam (`Regent_Light_Cone`): mesh and materials
    #[serde(default)]
    pub cone: Option<(u32, Vec<u32>)>,
    /// the shot (`m_pProjectileTweak`): its blast and trail (`scene.particle_systems`)
    #[serde(default)]
    pub blast: Option<TrapBlast>,
    #[serde(default)]
    pub trail: Option<u32>,
    /// its own effects by name (`scene.particle_systems`): a watch tower's search light on and
    /// off, its alert light on and off; a wall of light's cross spark and shock
    #[serde(default)]
    pub fx: std::collections::BTreeMap<String, u32>,
    /// walls of light: their spark emitters (`m_SparkEffects`, placed `Emitter`s on the pylons):
    /// where each stands, and their placed systems (`scene.particles`, lit while it is powered)
    #[serde(default)]
    pub sparks: Vec<[f32; 3]>,
    #[serde(default)]
    pub spark_particles: Vec<u32>,
    /// walls of light: the beams it strikes into what it shocks (`m_Beams`, placed `Emitter`s):
    /// each one's system (`scene.particle_systems`) and placement (Bevy-space matrix)
    #[serde(default)]
    pub beams: Vec<(u32, [f32; 16])>,
}

/// A Scaleform movie's timelines (`ui/<movie>/timeline.json`): its sprites' frames as the movie
/// stores them (display list changes, frame labels, the frame scripts' simple controls) and
/// the bitmaps its shapes are filled with, for playing its animated clips as authored.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Timelines {
    /// frames per second
    pub rate: f32,
    pub sprites: std::collections::HashMap<u16, SpriteTimeline>,
    pub shapes: std::collections::HashMap<u16, Vec<ShapeBitmap>>,
    /// every shape's bounds (x min, y min, x max, y max): masks are drawn by them
    #[serde(default)]
    pub bounds: std::collections::HashMap<u16, [f32; 4]>,
    /// exported symbols: name -> sprite
    pub exports: std::collections::HashMap<String, u16>,
    /// the text fields (`DefineEditText`), by character id
    #[serde(default)]
    pub texts: std::collections::HashMap<u16, EditTextDef>,
}

/// A movie's text field (`DefineEditText`): its box (stage units: x min, y min, x max, y max),
/// font (its name: `$NormalFont`, `$TitleFont`...), size, colour (RGBA 0..1), alignment (0 left,
/// 1 right, 2 centre, 3 justify), margins and leading, how it lays out, its initial text and the
/// variable it shows.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct EditTextDef {
    pub bounds: [f32; 4],
    pub font: String,
    pub size: f32,
    pub color: [f32; 4],
    pub align: u8,
    pub margins: [f32; 2],
    pub leading: f32,
    pub multiline: bool,
    pub wrap: bool,
    pub html: bool,
    pub text: String,
    pub var: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct SpriteTimeline {
    pub frames: Vec<TlFrame>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct TlFrame {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ops: Vec<TlOp>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<TlAction>,
}

/// `PlaceObject2/3` and `RemoveObject2`.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum TlOp {
    Place {
        depth: u16,
        /// moves (or replaces the character of) what is at the depth
        moved: bool,
        id: Option<u16>,
        name: Option<String>,
        /// [a, b, c, d, tx, ty]: x' = a x + c y + tx, y' = b x + d y + ty (stage units)
        m: Option<[f32; 6]>,
        /// multiply (0..1) and add (0..255) terms, rgba
        cx: Option<[f32; 8]>,
        /// a mask over the depths up to this one
        clip: Option<u16>,
        /// its filters set (`PlaceObject3`'s filter list: kept as they were when not)
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        filtered: bool,
        /// its drop shadow or glow filter, the first of them
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shadow: Option<FlashShadow>,
    },
    Remove(u16),
}

/// A placement's drop shadow (a glow: one with no distance) filter: its colour (RGBA 0..1),
/// blur (x, y), offset (its distance along its angle; stage units) and strength (the blurred
/// alpha's multiplier).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct FlashShadow {
    pub color: [f32; 4],
    pub blur: [f32; 2],
    pub offset: [f32; 2],
    pub strength: f32,
}

/// The frame scripts' controls of their own clip (anything else is left out).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum TlAction {
    Stop,
    Play,
    /// 0-based
    GotoFrame(u16),
    GotoLabel(String),
    /// `this._visible = ...`
    Visible(bool),
}

/// A shape's bitmap fill: the image (`ui/<movie>/<bitmap>.png`), its size as the movie declares
/// it and the fill matrix from its pixels to the shape (stage units), the shape's bounds (the
/// bitmap shows within them) and whether it tiles (a repeating fill).
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ShapeBitmap {
    pub bitmap: u16,
    pub size: [f32; 2],
    pub m: [f32; 6],
    /// x min, y min, x max, y max
    #[serde(default)]
    pub bounds: Option<[f32; 4]>,
    #[serde(default)]
    pub repeat: bool,
}

/// A Dunwall City Trials challenge (`DisDLC05GameInfo.m_Challenges`): its names and words, its
/// The barks' manager (`DisConvGlobalMan`): how many lines play at once near Corvo and further
/// off, each fire group's room and spacing (`Default__DisTweaks_ConvSettings`, the only data:
/// no tweak object of it ships), and each hook's group, refire and flags (the native hook
/// table, as roshan's r614/blink research read it from the executable, with the tweak's
/// `m_DialogHookOverrides`).
/// A weapon's aim assist (`DisTweaks_ProjectileAttack`), as the original's
/// `DisItemContext_AimAssistAttack` chooses with it (0x00C12B00 and on in the executable): of the
/// hit regions and things whose windows hold the crosshair, the one scoring least.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct AimAssist {
    /// "pistol", "crossbow"
    pub weapon: String,
    /// used with the mouse, with the pad (`m_bUseAimAssist` and `_Mouse`, `_Gamepad`)
    pub mouse: bool,
    pub pad: bool,
    /// the choice (`m_AimAssistChoiceInfo`): the angle (degrees) and distance (metres) the score
    /// measures against, and their weights; the distance also the reach
    pub max_angle: f32,
    pub max_dist: f32,
    pub angle_weight: f32,
    pub dist_weight: f32,
    /// the windows' scale beyond a distance (metres; `m_AimAssistDistReduceSettings`, the first
    /// passed taken)
    pub reduce: Vec<[f32; 2]>,
    /// the crosshair's time to slide onto the target (`m_fAimAssistBlendTime`)
    pub blend: f32,
    /// the mouse's groups, normal and zoomed, then the pad's (`m_AimAssistSettings_Mouse`...)
    pub groups: [AssistGroup; 4],
}

/// One of a weapon's aim assist groups (`DisAimAssistGroup`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct AssistGroup {
    /// its own reach (metres; `m_bUseGroupMaxDistance`)
    pub max_dist: Option<f32>,
    /// a character's hit regions (`m_Pawns.m_HitRegions`, by `eDisHitRegion`: none, head,
    /// torso, left leg, right leg, left arm, right arm)
    pub regions: [AssistInfo; 7],
    /// characters passed over: neutral, Corvo's friends
    pub skip_neutral: bool,
    pub skip_friendly: bool,
    /// the things it may choose besides (`m_ObjectsOfInterest`), the first matching taken: by
    /// their tweak (a path, matched along fallbacks) or else their class
    pub objects: Vec<AssistObject>,
}

/// A window of the aim assist (`DisAimAssistInfo`): whether used, its score's scale, the part
/// of the thing's own extent where the crosshair needs no help, and how far past its extent
/// the window reaches (pixels of a 1280 x 720 screen).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default)]
pub struct AssistInfo {
    pub on: bool,
    pub priority: f32,
    pub safe: [f32; 2],
    pub max: [f32; 2],
}

/// One of the aim assist's objects of interest (`DisAimAssistOther`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct AssistObject {
    pub tweak: String,
    pub class: String,
    pub info: AssistInfo,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct BarkRules {
    /// most lines playing at once: loud, quiet (`m_MaxDialogHooksAtOnce`, `_Quiet`)
    pub at_once: [i32; 2],
    /// no bark from further than this (m: `m_fMaxDialogDistance`); a speaker nearer than this
    /// is loud (`m_fDialogDistanceConsideredLoud`)
    pub max_distance: f32,
    pub loud_distance: f32,
    /// the random spread of a request's weight (`m_fHookWeightRandRange`)
    pub weight_rand: f32,
    /// by fire group (`eDisDialogHookFireGroup`'s order)
    pub groups: Vec<BarkGroup>,
    /// by hook (its name without `DDH_`)
    pub hooks: std::collections::BTreeMap<String, BarkHookRule>,
}

/// A fire group's room (`m_FireGroupConfig`): lines of it at once (loud, quiet; below 1 no
/// limit), of one initiator's, whether it ignores the overall limit, and how long it is shut
/// after one of its lines ends (s).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct BarkGroup {
    pub name: String,
    pub per_group: [i32; 2],
    pub per_initiator: [i32; 2],
    pub ignore_global: bool,
    pub min_between: f32,
}

/// A hook's row: its fire group, how soon the same speaker may say it again (s, a random time
/// between the two), and its flags (0x2 interrupts, 0x4 not interruptible, 0x8 battle sound,
/// 0x20 search sound, 0x1000 notice sound, 0x80 an AI hook).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct BarkHookRule {
    pub group: u8,
    pub refire: [f32; 2],
    pub flags: u32,
}

/// kind (`DDCT_Stealth`, `DDCT_Action`, `DDCT_Mobility`, `DDCT_Puzzle`), leaderboard, the scores
/// of its three medals (normal and expert mode), its map (`m_LaunchCommand` "start <map>").
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ChallengeDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub expert_description: String,
    pub kind: String,
    pub leaderboard: String,
    pub medals: [i32; 3],
    pub expert_medals: [i32; 3],
    pub map: String,
    pub can_end_early: bool,
}

/// A piece of the Dunwall City Trials' gallery (`DisDLC05GameInfo.m_Gallery`:
/// `DisDLC05GalleryItem`): its picture (`UI_<id>_S`, `UI_<id>_L`) and what unlocks it: so many
/// stars (`m_UnlockMedal`) in a challenge (by its leaderboard, `m_UnlockChallenge`) in normal or
/// expert mode, or every other piece of a mode's (`m_bUnlockedWhen<Mode>Completed`).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct GalleryItemDef {
    pub id: String,
    pub normal: bool,
    pub expert: bool,
    pub all_normal: bool,
    pub all_expert: bool,
    pub challenge: String,
    pub stars: i32,
}

/// A Dunwall City Trials scoring rule set (`DisDLC05Tweaks_ChallengeScoringRuleset`): its
/// rules and bonuses (`m_Rules`), its combo multipliers (`m_Multipliers`), and the statistics
/// its results screen lists (`m_ResultsMenuStats`: lookup, name).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct RulesetDef {
    pub name: String,
    pub rules: Vec<ScoreRuleDef>,
    pub multipliers: Vec<ScoreRuleDef>,
    pub stats: Vec<(String, String)>,
}

/// One of a rule set's rules (`DisDLC05ScoringRule_*`, `..Bonus_*`, `..Modifier_*`,
/// `DisDLC05ChallengeRule_Combo_*`): its name in the set, its entry (what the results call
/// it), its class, its base gain (`m_iBaseGain`), its gains by victim (`m_NpcBaseGains`: the
/// story group, gain, entry), its other numbers (`m_fTimeOut`, `m_fTimeBetweenTwoKill`...).
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ScoreRuleDef {
    pub name: String,
    pub entry: String,
    pub class: String,
    pub base_gain: i32,
    pub gains: Vec<(String, i32, String)>,
    pub params: std::collections::BTreeMap<String, f32>,
    /// its kinds of a scoring's flair (`m_Modifiers`: `DisDLC05ScoringModifier_*`)
    #[serde(default)]
    pub modifiers: Vec<ScoreModifierDef>,
    /// its enum-valued settings (`m_AssassinationType`...)
    #[serde(default)]
    pub kinds: std::collections::BTreeMap<String, String>,
    /// its numbers set by index (`m_EggGains[1..5]`, `m_AttentionLevels`...): those not set
    /// its class's
    #[serde(default)]
    pub lists: std::collections::BTreeMap<String, Vec<Option<f32>>>,
}

/// A scoring rule's modifier (`DisDLC05ScoringModifier_*`): its name, class, the entry it
/// scores under, its extra gain and that of its first use (`m_iNoveltyExtraGain`), its other
/// settings.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ScoreModifierDef {
    pub name: String,
    pub class: String,
    pub entry: String,
    pub extra: i32,
    pub novelty: i32,
    pub params: std::collections::BTreeMap<String, f32>,
    pub kinds: std::collections::BTreeMap<String, String>,
}

#[cfg(test)]
mod dist_param_tests {
    use super::DistParam;

    #[test]
    fn parameters_map_their_input_range_onto_their_output_range() {
        // (the Drop Attack trial's speed lines: 0..3 set, 0..1 taken)
        let p = DistParam { name: "CameraSpeed_Rate".into(), input: [0.0, 1.0], output: [0.0, 1.0], mode: 0 };
        assert_eq!(p.map(3.0), 1.0);
        assert_eq!(p.map(0.25), 0.25);
        assert_eq!(p.map(-1.0), 0.0);
        let abs = DistParam { mode: 1, input: [0.0, 10.0], output: [100.0, 200.0], ..p.clone() };
        assert_eq!(abs.map(-5.0), 150.0);
        assert_eq!(DistParam { mode: 2, ..p }.map(7.0), 7.0);
    }
}

#[cfg(test)]
mod npc_type_set_tests {
    use super::NpcTypeSet;

    /// The statistics' civilians: from `Pwn_Civ_Base`, less the excluded lineages.
    #[test]
    fn civilians_come_down_from_their_base_less_the_excluded() {
        let set = NpcTypeSet { tweaks: vec!["Pwn_Civ_Base".into()], excluded: vec!["Pwn_Weeper_Base".into()] };
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(set.holds(&l(&["Pwn_Aristo_F_1", "pwn_civ_base"])));
        assert!(!set.holds(&l(&["Pwn_WeeperMiddle_F_1", "Pwn_Weeper_Base", "Pwn_Civ_Base"])));
        assert!(!set.holds(&l(&["Twk_Pawn_Havelock_HC", "Pwn_Guard_Base"])));
    }
}
