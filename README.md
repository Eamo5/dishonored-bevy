# Dishonored — Bevy rewrite

A re-implementation of Dishonored (2012) on the [Bevy](https://bevyengine.org) engine (0.19).
It reads the content of an installed copy of the original game (Unreal Engine 3 packages),
converts it once into GPU-ready cache files, and re-creates the game in Rust: the original
levels, materials (the D3D9 shaders translated to WGSL), lightmaps, animations, sounds and
music (Wwise), level scripts (Kismet and Matinee), interface art and fonts (Scaleform), and
the gameplay data of the original tweak objects.

No original game data is included in or produced into this repository; the cache is built
locally from your own installation.

## Requirements

- An installed copy of Dishonored (Steam). The game folder is found automatically on common
  Steam library paths; otherwise set `DISHONORED_DIR` to the folder containing `DishonoredGame`.
- Rust (stable) and a GPU with BC texture compression support (any desktop GPU).
  Builds are tuned to the building machine's CPU (`target-cpu=native` in `.cargo/config.toml`);
  remove it to make binaries for other machines.
- Optional: ffmpeg on the path (or `DH_FFMPEG`) to convert the Bink movies (the intro, the
  loading screens' loops, the title card, the credits); without it they are left out.
- **A modded install.** Mods installed with TFC Installer keep each file they replace in
  `TFCInstallerBackups\<n>\`.
  - Texture packs (sets that left `*.tfcInstalled`, such as the HD texture packs) are used as
    installed.
  - For any package another mod replaced (for example a "patches" mod that rewrote the powers'
    tweaks, throwables and level scripts), the cooker reads the copy from before that mod
    (`upk::original_path`). So the game's values are the shipped game's, with HD textures.
  - `DH_MODDED=1` cooks the install as it is.

## Quick start

```sh
# 1. Convert everything up front (a few minutes the first time, ~3 GB in ./cache)
cargo run --release -p dhtool -- cook-all         # the missions (and the movies, through ffmpeg)
cargo run --release -p dhtool -- cook-audio       # Wwise banks
cargo run --release -p dhtool -- cook-ui          # fonts, interface art
cargo run --release -p dhtool -- cook-gamedata    # powers, charms, stores, texts, campaign scripts
# (maps cooked before a change to the conversations: their conversations alone brought up to the
#  cook's from the level packages under DIR, `<name>.upk` or TFC Installer's `.upkBackup`)
cargo run --release -p dhtool -- patch-dialogs DIR [map...]
cargo run --release -p dhtool -- patch-post DIR [map...]     # the same for the level's grade
cargo run --release -p dhtool -- patch-matinees DIR [map...] # the same for the scenes' tracks
cargo run --release -p dhtool -- patch-anims DIR [map...]    # the same for clips on the wrong bones
cargo run --release -p dhtool -- patch-npcs DIR [map...]     # the same for squads' caps and the story's people
cargo run --release -p dhtool -- patch-ops DIR [map...]      # the same for the scripts' colours and linked pickups
cargo run --release -p dhtool -- patch-effects DIR [map...]  # the same for gameplay effects a map hasn't, of materials it has
cargo run --release -p dhtool -- patch-barks DIR [map...]    # and the characters' barks
cargo run --release -p dhtool -- patch-objectives DIR [map...]  # and the objectives' tasks
cargo run --release -p dhtool -- patch-music DIR [map...]       # and the characters' fight music
cargo run --release -p dhtool -- patch-locks DIR [map...]       # and the scripts' locked usables
cargo run --release -p dhtool -- patch-gamedata DIR               # and the statistics' civilians
# (a map started directly takes the story so far as begun; DH_FLAGS=guid[,guid=0...] sets story
#  flags as a campaign would have left them: The Brigmore Witches' store before Drapers Ward is
#  b2d85b214c1f1c11dec77fb61830fcdf)

# 2. Play
cargo run --release -p dishonored                      # main menu (New Game starts at Dunwall Tower)
cargo run --release -p dishonored -- --map L_Streets1_P
```

If a map hasn't been cooked yet, the game converts it on first load (with a progress screen).
Loading a cooked map takes about 0.1–0.6 s.

### Game options

| Option | Meaning |
| --- | --- |
| `--map NAME` | Map package to load (`L_Prison_P`, `L_Tower_P`, `L_Pub_Day_P`, ... — see `cache/maps`) |
| `--spawn N` | Use player start N (default: the mission's opening start, else the safest entrance) |
| `--recook` | Re-convert the map before loading |
| `--tex N` | Maximum texture size when cooking on demand (default 2048: the original PC textures' full size) |

A map started directly gives Corvo what he would have by then: Blink after the Outsider's
dream, the pistol, crossbow and Heart from the Hound Pits, some runes, and the campaign's flag
for the place, by which the Heart speaks of it (before, those of all the missions before it).
The dream itself comes before them: no pistol, crossbow or Heart (the Heart is the Outsider's to give there). It counts as a game started properly
(`Global_RealGameStarted`): the base game's flag, and now the packs' too, every flag their
campaign scripts set as that event goes off (The Brigmore Witches' in `DLC07_SF_Global`).
Before, a Brigmore Witches mission started from its missions page ended in a black screen:
after Daud's last fight the ending's way to its film and the credits is gated on that flag.

## Controls

The original PC bindings (`DefaultInput.ini`); the keyboard ones can be changed in
Options > Controls (prompts and tutorials name the keys bound). Options also hold mouse
sensitivity and inversion, field of view (UE3's horizontal angle, as `DefaultCamera.ini`'s
`m_fDefaultFOV` 75: at 16:9 about 47 degrees tall; the arms drawn with the world's, but for
the mask's zoom, which leaves them as they were: `m_fCurFOV_Arms`, its `m_bLockArms`; as
roshan's r614/blink research measured against the original), master / music / effects / voice volumes,
subtitles, brightness (scaling the level's display gamma in its colour LUT), windowed or
fullscreen display, vertical sync and the crosshair.

| Input | Action |
| --- | --- |
| WASD / Space / C / Shift | Move / jump and mantle / crouch (sneak) / sprint |
| Q / E (hold) | Lean |
| Left mouse | Sword attack |
| Ctrl (hold) | Block (timed = parry); behind an unaware enemy: choke (keep holding) |
| Ctrl + left mouse | Blood Thirst fatality (adrenaline full) |
| Right mouse | Use the left hand: power, pistol, crossbow, gadget, the Heart |
| 1–0, mouse wheel | Shortcuts (the original auto-assign order) |
| Middle mouse (hold) | Quick-access wheel (time slows) |
| F | Use (doors, pickups, levers, whale oil tanks, rewire, alarms); pick up / drop a body |
| Left mouse (falling onto someone / carrying a body) | Drop assassination / drop the body |
| Alt | Zoom (mask optics; F while zoomed: the second lens) |
| R / T | Health / mana elixir |
| J (Tab / Shift+Tab: pages, Left/Right: sub tabs, arrows: lists, Enter: act) | Journal: objectives, notes, powers (runes), bone charms, inventory |
| F or Enter (hold 1 s) | Skip a scene (the HUD's skip gauge fills round) |
| F5 / F9 | Quicksave / quickload |
| Esc | Pause menu |
| F3 / V | Debug overlay / noclip |
| F4 | The original's debug exec `KUWA`: the post-process graph's painterly Kuwahara branch |

A gamepad plays as the original's default control scheme (`m_PadBindingSet1`; the other three
are in the settings file, `pad_binding_set` 0-3):

| Pad | Action |
| --- | --- |
| Left stick / click | Move (slower below full) / sprint (until he slows) |
| Right stick / click | Look / zoom |
| A / B / X / Y | Jump / sneak / use / lean (with the left stick) |
| RT / LT | Sword / left hand |
| RB / LB (hold) | Block / quick-access wheel (either stick points; B / X drink a health / mana elixir) |
| D-pad | The pad's four shortcuts (in the wheel: put what it points at on one) |
| Back / Start | Journal / pause menu |
| In menus: D-pad or left stick, A, B, X / Y, RB / LB, RT / LT | Steer, act, back, the help bar's extra buttons, tabs, sub tabs |

## What's in

- **Powers** (levels, ranges, durations from the original tweaks): Blink (its target marked as
  `Twk_Blink` marks it: `Blink_Ground_01` on the ground, `Blink_Mantle_01` on a ledge it will
  climb, `Blink_Fall_01` in the air it will fall from; the world slows as he goes, its own layer
  of time falling toward 0.05 over `m_fBendTimeDownTime` from the release and rising back over
  `m_fBendTimeUpTime` from wherever it got to once he arrives, as roshan's r614/blink research
  decoded the power; Corvo's own pace stays (the release asks the engine's time-dilation helper
  for world 0.01, kept at 0.05, player 1: 0x00BFCA7D), and the world's slowings multiply, as the
  helper folds its layers each tick (0x009FCBC0, decoded for this rewrite): a short hop leaves
  the world near 0.94; `DH_BLINK_LOG`), Dark Vision, Bend
  Time, Wind Blast (its gust from his left hand by its level, its own under water
  (`m_EffectTemplate`, `m_UnderwaterEffectTemplate`), the ground under him kicked up, dirt or
  water with its burst (`Windblast_Ground`), and a puff where its front meets the world in its
  cone (`Windblast_Wall` / `_Floor` / `_Ceil`: `Windblast_GroundImpact_01`, traced along its
  middle and two rings, the puffs at least 2 m apart, our reading of its sweep), and its gust on
  the body of whoever it strikes at least `m_WindBlastEffectMinForce` (0.15) of its force
  (`Twk_Pawn_DefaultNPC`'s `m_WindBlastEffectTemplate`, `Windblast_NPC_02`; before, none); it turns back every projectile in its cone, as
  the original's gathers every actor (roshan's r614/blink research): grenades, a tallboy's
  arrows, a krust's spit, bolts),
  Possession (animals, and unaware people at level 2; inside a wolfhound,
  a swarm's rat or a fish Corvo has its body, `DisTweaks_Possessable`'s size and speeds: a rat
  keeps to the surface of water, a fish swims anywhere in its water without breathing; a river
  krust stays rooted and spits where he looks), Devouring Swarm
  (the original rats); enhancements Vitality, Blood Thirst, Shadow Kill, Agility. Runes buy
  them in the journal. Mana regenerates a portion above the last expense, like the original,
  with the pawn's `m_pStartManaRegenSound` (`Snd_UI_Ingame_Regen_Mana`) as it starts refilling
  (our reading of when: the first step after the delay); before, it refilled silently. So does his
  health as it starts healing (his combat tweak's `m_pStartRegenSound`, `Snd_UI_Ingame_Regen_Life`).
  A power cast without the mana for it gets the left hand's empty gesture (`Powers_OutOfMana`)
  and its sound (`Snd_Power_Empty`), with no line, as the original.
  The pistol or crossbow fired with nothing loaded clicks dry (their `m_pNoAmmoSound`,
  `Snd_Weapon_Gun_Corvo_Empty`); before, it made the powers' no-mana sound.
  Going into a host plays the original transition (`POSSESSION_IN_INST`, a
  `MaterialInstanceTimeVarying` whose parameter curves are cooked into `scene.post_curves`:
  the eye opening, the retina's veins, the host's view coming in), coming out
  `POSSESSION_OUT_INST`; inside, the view takes the possession node's warp and grading,
  warping harder as the end nears (`m_WhileMaxDistort`, `m_WarnMaxDistort`).
  The Mark of the Outsider glows on his hand as he casts or switches powers: the first-person
  clips' own particle notifies (`AnimNotify_PlayParticleEffect`, `Ps_Tattoo_Glow_*` at the
  arms' `Tattoo` socket, cooked into `scene.arm_fx`), drawn with the arms.
- **Dark Vision as the original draws it** (`Twk_DarkVision` and the post-process graph's Dark
  Vision node, `AltScreen_Effects.PostProcessChain.Test_PPG`): the eyelid closes (top and
  bottom, `PPG_EyeLidFinal_Mat`) and opens from the middle on the power's look
  (`PPG_DarkVisionFinal_Mat`: darkened corners), the world takes the tweak's
  `m_StaticUberAdjustement` (desaturated sepia) over the level's grading and, as the power comes on,
  its `m_DynamicUberAdjustement` over that (more exposure, contrast and film grain: 0x00BEE8D8,
  0x00BEE8F0; before, only the first was applied, and the world was a pale brown where the original's
  is a deep orange: at one brightness (85, 59, 46), now (85, 41, 14), in a capture of the original
  (84, 38, 15)), and living beings
  are drawn as souls (`DarkVision_PMAT` / `DarkVision_Souls_INST`: yellow, brighter at the
  silhouette, a stirred behind colour through walls, fading out at the power's reach) into a
  mask mixed over the graded image in display space. What it shows, as the original's power
  gathers it (every tick, within its reach about the camera, through walls) and each class's
  `IDisSoulRenderInterface` answers (decoded for this rewrite from the user's own
  Dishonored.exe): at level 1 the living and the dead (characters and their bodies, not ashes
  or the electrocuted; rats, fish, river krusts, severed limbs); at level 2 also items (green:
  key items, `m_bIsKeyItem`, not money or bottles; launchers not yet emptied; placed gadgets,
  grenades and arrows in flight) and mechanisms (blue: by the actors' and their tweaks'
  `m_bVisibleAtLevel1` / `2` and `m_SoulMaterialToUse`, cooked as `Instance::soul`: levers,
  valves and panels, whale oil tanks, arc pylons and the walls' eyes, modules and generators,
  the oil wiring's cables, watch towers, climbables, armed tripwires; never a wall's beams or
  a door). Characters' sight shows as the original cone particles from their eyes
  (`Ps_DVision_VCone_Blue_01`, red eyes in a fight) and heard noises as `Ps_DVision_Sounds`.
  The soul and composite shaders are the original pixel shaders (`dhtool mapshader`) by hand;
  the soul pass is a custom render phase on Bevy's mesh pipeline after the grading pass, for the
  player's view alone (a water mirror's has no depth to tell the seen from the hidden by; asked for
  them, its pipeline failed to build wherever water was mirrored).
- **The post-process graph's screen warps** (`ppgraph.rs`): the original vector-field
  materials (`PPG_BendTimeVectors`, `PPG_BlinkVectors`, `PPG_UnderWaterVectorField`,
  `PPG_KOVectors` (a scripted knock's, `Epp_Knocked`: running out after 4 s on its own as the manager's `m_KnockOutTimer` does, as no script stops the Prison's torture or blast ones; before, their smear stayed on the screen through the escape), the plague's `PPG_AdrenalineVectors`), their `TPpMaterialPixelShader`
  translated at load (`ue3prog::build_post`), drawn in turn into a quarter-resolution float
  field the way the graph's switches chain them, then the original motion blur
  (`FArkPpMotionBlur2PixelShader`, `ue3prog::build_global`) shifts the image by the field's
  offset and smears it along its vectors, in the blur node's two passes (`m_PassCount`), the second
  over the first's image in steps a quarter as long and without the offset (0x00921990): sixteen
  samples along each vector. Before, only the first was drawn, and its four showed as separate
  copies of the image. Bend Time warms up into a radial zoom and noisy
  edges with its node's grading (post desaturation 0.95) over `Twk_BendTime`'s post effect
  warm-up and cool-down; Blink's aim bulges the lens with `Twk_Blink`'s warm-up wobble, the
  move zooms (`m_fMoveBlurMaxStrength`) and the arrival wobbles away
  (`m_CoolDownWobbleCount`); under water the image ripples. The scripts' screen effects
  (`DisSeqAct_PostProcess`): `Epp_Knocked` blurs along the view's turning and blends in the
  last frame (`KO_Combine` / `TEST_PPG_BackupRed`), `Epp_Weepers` takes the plague's warp and
  green, grainy grading, and `Epp_MaskOn` (Piero handing Corvo the mask on the first morning at
  the Hound Pits, the returns there) puts the mask's lens over the view (`LensSwitch`'s
  `PPG_LensVectors` and `PPG_LensCompose`) through Corvo's `m_MaskOnBlurPhases`: each phase's
  blur, bend, inner and outer radii (`EffectStrength`) and frame (`MaskOpacity`) from its
  `m_fStart`, eased into the next (our reading), clear again at 19.7 s and over at
  `m_fMaskOnCompleteEffectDuration` (20 s), or as the scripts let it go (the scene skipped).
  Before, it was ignored. (Its blue flash, `m_fMaskOnBlueFlash*`, isn't drawn: no material of
  the graph takes it.) Each node's own grading (`m_bOverrideUberPp`, cooked into
  `gamedata.post_nodes`) layers over the level's like Dark Vision's. `DH_NO_PPG=1` turns the
  branch off.
- **Depth of field** (`dof.rs`): the level's (or the scripts') far blur, as the original's
  `FArkPpDofDownsample` + DOF uber pass do it: the scene mixed with a quarter-resolution copy
  by `saturate((depth - focus) / radius) x far blur`, before the grading, softening distant
  views. `DH_NO_DOF=1` turns it off. The scripts' and the tweaks' focus distances and radii
  (`DisSeqAct_UberPostProcess`, a power's or the music box's grade) are scaled as the level's
  are, a hundredth of a metre to the unit; before, they were scaled for real-world units (1.905
  cm), putting the Tower's and the trials' focus nearly twice as far as the scene it was set for.
- **The Heart**: Corvo has it once the Outsider gives it (`DisSeqAct_AddInventoryItem` of
  `Twk_Inv_HeartCorvo`) or a start loadout lists it, no sooner: the Tower's pistol, given as
  the assassins attack, no longer brought the Heart (and the crossbow) with it, nor the
  Prison's. Held in the left hand as the gadgets are (`Gadgets_Idle`), its fingers about
  it in its own grip (`Ply_Gadgets_Heart_as`'s `Gadgets_Heart_Fingers_Idle`, on the finger bones
  alone), glowing faintly while in hand (`m_pGlowFX` `heart_glow` at its rig's `Glow` socket,
  `m_GlowFXSocket`; before, it had no glow); beats faster near runes and bone charms: its pulse's rate (`m_fMinPulseRate` 0.25 to
  `m_fMaxPulseRate` 4) is its beating clip's pace (`Heart_Beat`, our reading), and its beats are
  the clip's own, a lub and a dub (`DisNotify_Heartbeat` at 0.24 and 0.54 s, now cooked: each
  its `m_Heartbeats` sound, `Heart_Gadget_Beat_1` and `_2`, and rumble), so what is heard and
  felt keeps time with the heart pumping in his hand; before, the beats came on a timer of
  their own, evenly spaced, while the heart pumped at one pace. Put away it still beats now
  and then while one is in reach (`m_bUnequippedHeartBeats`: `Heart_Gadget_Beat_1` and its
  rumble every `m_fUnequippedHeartBeatsFrequency`, 3.5 s, our reading of it as a period); before,
  it was silent. Taken up and put away it has its own sounds (`m_pEquipSoundEvent`,
  `Heart_Gadget_Equipped`; `m_pUnequipSoundEvent`, `Heart_Gadget_Unequipped`, its beats fading).
  It whispers the original secrets about
  the person targeted (by story group) or the place Corvo is in (the flag the campaign sets as he
  comes to a mission and clears as he leaves it: a chain of `DisConv_CheckStoryFlag`s, each unset
  leading on to the next, past them all what it says anywhere; before, the checks were taken the
  wrong way round, and it spoke of the Hound Pits' basements wherever he was), or about the rats or
  the River Krusts when one is aimed at (the targeted hook's first two ways, the heart's
  `m_ValidAmbientTargetTypes`; before, they had the place's lines), its murmur
  (`m_FlavorSoundEvents`: `Snd_UI_Heart_Whisper`, a loop hushing the world's sound by 25 dB)
  stopped as the line ends (`Snd_UI_Heart_Whisper_Stop`, the world's sound back up); before, the
  murmur looped on, and the world stayed hushed, after the first whisper. Held, it marks the
  runes and bone charms still to be found with the HUD movie's `runeMarker` /
  `boneCharmMarker` as `m_RuneMarkerSettings` / `m_BoneCharmMarkerSettings` place them (90% at
  10 m to 150% at 5 m, fading as Corvo nears, the pickup's name shown near the middle (its
  interactable's `m_Name`, as the exe's marker sets it), kept at the screen's edge with the
  locator turned toward them when off it); with one within its reach and
  the Heart not in hand, the pawn's `m_HeartTargetTutorialMessage` ("Rune or Bone Charm
  nearby. Equip the Heart.") comes up once per approach.
- **The journal as `UI_Journal` draws it** (`jview.rs`, `journal.rs`), in the original's tab
  order (Objectives, Notes, Powers, Bone Charms, Inventory): the pause screens' drifting
  backdrop, the tab bar (`lib_mTabs_tab_s`, the chosen tab light and lifted), each page's own
  panel, sub tabs (`j_SubTabsBkgd`), lists and details panel laid out as the page classes do
  (`j_ObjectivesScreen`, `j_LogsScreen`, `j_PowersScreen`, `j_BoneCharmsScreen`,
  `j_InventoryScreen`). Objectives: the level scripts' objectives and tasks under their
  `PRIMARY` / `OPTIONAL TASKS` headers (the tracked ones' markers, the chosen one bracketed)
  beside the chapter's targets and briefing. As the exe's list, only the active objectives and
  their tasks to do show; the help bar's `SHOW HISTORY` (`OnToggleObjectivesListHistory`)
  brings back the finished ones, ticked or crossed. Its `HIDE / SHOW OBJECTIVE MARKER`
  (`OnToggleHUDMarker`) turns the chosen objective's markers off or on in the world, kept in
  saves; it is locked on a finished objective. The
  mission's clues beside its picture; its items (the abstract items whose
  `m_JournalDisplaySection` is the class's `DJIS_Mission`: Heretic's Brand, the rat viscera, Lady
  Boyle's invitation... as cards with their `m_JournalIconName` pictures; picking one up puts it
  in the pickup log rather than the note reader). Notes: written notes (and the location
  maps, drawn in the details), books, audiographs (the help bar's `PLAY AUDIOGRAPH` / `STOP`, a
  note's `READ` opening it in the note reader). Powers: the
  six powers and four enhancements on their discs (lit when owned, the buy arrow when the
  runes allow, the `ACQUIRE` / `UPGRADE` tooltip that buys once the original's question is
  answered yes: `t_Q_BuyPower`, "Do you want to buy this power (Blink) for 3 runes?", in the
  message box; the help bar's `SEE TUTORIAL` reads the power's tutorial, as
  `OnPowerInfosRequest` does), with the mana it takes (`Very
  Low`... `None`), cost and runes in the details over its two levels — `LEVEL I` / `LEVEL II`
  with their badges, `(acquired)`, each level's words and the strategic tips (`RPG.int`'s
  `DisUISelectionType`), pale once acquired, the wheel scrolling them. Bone charms: the charms found, worn ones in their sockets, the slot bar
  (`ACTIVATED BONE CHARMS: n/m`), the help bar's `ACTIVATE` / `REMOVE` wearing the chosen
  one or taking it off.
  - Daud finds his own charms (each story's `m_pCharmListTweaks`: "Bird of Prey", "Void
    Surge"...). Before, he found Corvo's.
  - The Brigmore Witches' corrupted charms are their own pickup: those laid about the Drapers
    Ward, its sewers and ship, and Brigmore (`DisDLC07WhaleBoneCharmCracked`, not cooked before),
    and the one the scripts put in one of Coldridge's cells (its factory's `Spawn Location`). Each is one of the
    pawn's `m_pCrackedCharmListTweaks` (Vengeance, Tank, Zephyr, Splintering Bolts, Shivering
    Silhouette, Statuesque, Power Slash, Witch's Skin, Leverage).
  - Picking one up: its song, its sound, the HUD's "n/t Corrupted Charm found" and "New
    Corrupted Charm added", the corrupted charms' tutorial note the first time, and the count
    behind the statistics' "Corrupted Charms Found".
  - In the journal it has its own picture (`DLC07_CrackedCharm`), with its benefit and penalty
    on their own lines.
  - Worn, every attribute it names changes as its modifier says (`SetVal`, `AddVal`,
    `AddBasePercent`). These attributes now take effect too: the damage he takes
    (`DamageTakenMultiplier`); mana spent before health (`UseManaForHealth`); swimming speed;
    sword damage (`MeleeDamageBonus`); bolt damage (`ArrowDamageMultiplier`); bowmen's and
    krusts' misses; how visible he is, and invisible standing still (`Visibility`,
    `VisibilityNotMovingMultiplier`); and Pull's reach, speed and cost.
  - Before, the corrupted charms were taken as Corvo's bone charms.
  - Script: `take [LABEL]` takes the nearest pickup so named.
  Inventory: the original sub-tabs — `RESOURCES` (coins,
  elixirs, runes), `KEY RING`, `GADGETS` (his blade, pistol, crossbow, the Heart; grenades,
  springrazors, rewire tools), `AMMO`, `UPGRADES` — as the 4 x 3 tilted cards with counts,
  the chosen one's picture, name and description beside them; an elixir chosen is drunk from
  there (its help bar's `CONSUME ELIXIR`, `ConsumeElixir`). Each page has the help bar the
  journal sets (`SetHelpBar`: the original's bar, its entries as the page's help ids list them,
  `EXIT` last; Shift is X, Alt is Y). Shapes cut out of bitmaps (the
  targets' brush frames) are drawn at cook time with the bitmap as their pattern. It moves as
  the movie does: the page fades up as the journal opens (0.3 s), slides 250 in from the side
  it was moved towards when its page or sub tab changes (`SetContent`: 0.25 s, Strong.easeOut,
  the sub tabs staying put), and fades as it grows to 105% when put away (`CloseJournal`).
  It has the tabs the exe makes available: the Powers once he has runes, a power or an
  enhancement (`PowersTabAvailable`), the Bone Charms once he owns a charm, so the Prison and
  the Tower's opening show only the Objectives, Logs and Inventory. Its key opens it on the
  Objectives, as the exe asks the movie's `StartTabIndex`. With a
  tutorial window on screen, the key opens the window's own tab instead (its `m_JournalTab`:
  the rune's Powers, the bone charm's Bone Charms, the mission clues' Objectives on their sub
  tab) and puts the window away. Tabs flash as `Req_FlashingTabsBitfield` gives them: the
  Powers while the runes would buy a power or enhancement, the Bone Charms after a charm is
  picked up until the page is seen (the HUD's `m_bHasNewBoneCharm`, kept in saves). Each shows
  its update badge looping (`icUpdate_mc`) until it is left. The rune's window ("New Rune
  added") comes up with each rune while the runes would buy something, and the charm's with
  each charm, as the HUD's pickup raises them.
- **The main menu's missions as `UI_MainMenu` draws them** (`missionscreen.rs`): `MISSIONS`
  on the front bar (always there, after `NEW GAME`, as the original's bar has it) opens
  `m_missions`: "Choose mission to play from" on its brush, and the missions as the exe lists
  them (`OnMissionsClicked`: up to the furthest mission started, each by its start's save,
  `SGS_DisMission0..8`), as cards (`m_missions_item`) in the slide: its number (`01`...), its
  picture (`MissionsScreen_<x>_Large`, whole and centred on its loader), its chapter's name
  up its banner, a padlock on one whose start isn't saved (`stop_lock`). The chosen card is
  whole and raised, the next ones at 80%, then 75%, the rest 70%, the row slid to it
  (`SlideMenu.SetItemsSize`). Left / Right choose, Enter plays the mission's start again
  (`OnMissionSelected`: not asked), Escape goes back. Its help bar offers `ACCEPT`, `MISSION
  STATS` and `BACK`: X (Shift) shows the chosen mission's statistics as they were last shown
  (`OpenMissionStats`), with `BACK` only, from the record the profile keeps of each mission
  (`missions.json`, as the exe keeps one a mission: each row's value, the summary's story
  flags); a mission without one has the entry dimmed.
- **The save and load screens as `UI_LoadGame` draws them** (`savescreen.rs`): the list turned
  -2.5 degrees, each save on its brushed card with its mission's strip (`UI_Mission_Small`),
  its date in the original's `m_DateFormat` (local time) over its chapter (`AUTOSAVE - ` /
  `QUICKSAVE - ` before it), the chosen card light; saving offers `CREATE A NEW SAVE` first,
  while there is room among the original's 40 manual saves (`SGS_Dishonored0..39`);
  in the main menu the chosen save's mission picture with its date and name up the turned
  banners (`LoadGameDetails`). Its help bar (`SaveList`): `ACCEPT`, `DELETE SAVE` (X, Shift:
  asked first, "Do you want to delete this save?", then the save is gone), `BACK`.
- **The options as `UI_OptionsMenu` draws them** (`optscreen.rs`): every setting of the
  original's `EProfileSettingID` in its order, with `ArkProfileSettings`' defaults and ranges
  (`General`: Gameplay — difficulty, `Kill Cam Mode`, `Auto Use Mana Elixir` (a power short of
  mana drinks a remedy), `Auto-Save In Journal` (opening the journal saves to the autosave, not
  in a fight: `m_bDisableAutosaveInCombat`), `Head Bob Amount`, `Chains Climbing Relative to
  Camera` (looking down, forward climbs down) — and User Interface: `Show Health/Mana Gauges`
  Off / Contextual (a while after they change, and while low) / Always, objective popups,
  tutorial notifications (the hints and their window), interactions (the window by the
  crosshair), focus highlight, pickup log, contextual icons (the special moves'), player stance
  (the stealth shroud), objective, grenade, awareness and Heart markers, `Crosshair Style`
  Off / Simple (the dot alone) / Normal, `Crosshair Movement` (the reticles open with the
  weapon's dispersion), `Crosshair Opacity`; `Controls`: Keyboard Mapping, Mouse Settings
  (sensitivity, `Smoothing`, invert, `Auto Aim` and its strength, `Aim Assist` (the aim's
  friction) and its strength: both off for the mouse by default), Gamepad Settings (the same
  four, on by default; `Control Scheme`, the original's link,
  "Modify controls scheme", showing the scheme while not chosen, to its own screen as
  `GamepadMapping` draws it: over a dark veil, the pad's picture (`UI_GamepadMapping`) and each
  button's line of the scheme (`m_GamepadMapping1`..`4`) by its button's icon, the scheme's
  stepper Type A to D on its line; Left / Right show the others, Enter keeps the one shown,
  Escape puts it back; `Vibration` (the rumble, below), `Look X Sensitivity`,
  `Look Y Sensitivity` (0-100, 50 the tweaks' own rates, halved at 0 and doubled at 100),
  `Invert Y`); `Graphics`: brightness (its row the original's link,
  "Modify brightness", to its own screen as `GammaSetting` draws it: the setting's name over
  "Adjust brightness until you can barely see the darkest symbol", its slider, and
  `UI_Gamma.GammaImage`'s five Outsider's marks taken down to `m_BrightnessValues` (0.2% to
  20% of their grey) in their faint frames, shown as the brightness would show them; Left /
  Right change it as it shows, Enter keeps it, Escape puts it back), `Video Settings` (the
  original's link, "Modify video settings", to its own screen as `VideoSettings` draws it: over
  the options, a dark veil and a torn paper turned -2.5 degrees coming in from 120%, "VIDEO
  SETTINGS", its lines `Fullscreen`, `Vertical sync` (Off / On, the chosen word underlined) and
  `Resolution` (the display's video modes in a drop list: seven at a time, the one set dotted;
  an exclusive full-screen mode, or the window's size), APPLY and CANCEL with their keys' icons;
  its changes wait for APPLY, which puts them on the display and asks "New settings have been
  applied. Are they correct?" over a 10-second countdown, yes keeping them, no or the
  countdown's end putting them back; CANCEL leaves them as they were), field of
  view (65-110), `Texture Details` Low / Medium / High (a level loads its textures up to 512,
  1024 or their full 2048), `Model Details` Normal / High (the characters' lesser LODs at a
  distance, or never), `Light Shafts`, `Anti-Aliasing Mode` Off / MLAA (SMAA) / FXAA (over 4x
  multisampling), `Rat Shadows` (the swarms' rats cast shadows; off as the original's
  `bAllowRatsShadow`); `Audio`: the volumes, `Subtitles Mode` Off / Main Dialogue (only the lines
  authored main subtitles: no barks) / All Speeches, `Speaker Configuration` Auto / Stereo / 5.1 (see Sound below)) as tabs along the
  screen's -4 degree slant, their sub-categories on the
  dark band, the settings' rows with the original widgets — two choices side by side, a value
  between arrows, a slider's thumb with its number, a key binding's box — labelled with the
  original words (`Settings.int`). Tab / Shift+Tab and Q / E move between them; the help bar's
  `RESTORE SETTINGS` (X, Shift tapped: `Options_main`) restores the category's settings.
- **Weapon dispersion and recoil** (`aim.rs`): the pistol's and crossbow's shots stray within
  a cone that closes to the weapon's least dispersion while Corvo keeps steady and opens to its
  most as he sprints, leaves the ground or blocks (`DisTweaks_WeaponRanged_Attributes` by
  difficulty, `m_bMaxDispersionOn*`, at its interpolation speed; the accuracy upgrades'
  `Attribute_Dispersion*` off it). The dispersion is how far the reticle's brackets stand out
  (`Crosshair_Gun.SetDispersion` / `Crosshair_Crossbow.SetDispersion`: moved, turned and dimmed
  as it opens), so the shot lands within them; each shot kicks the view up
  (`m_fCamRecoilOnFire` less `Attribute_RecoilReduction`) and it settles. The reticles' brackets
  also take the crosshair state (empty, over an enemy) as `SetCrosshairState` sets them.
- **Auto aim** (`aim.rs`), as the executable's `DisItemContext_AimAssistAttack` does it
  (0x00C14290 and the functions it calls, decoded for this rewrite from the user's own
  `Dishonored.exe`; roshan's r614/blink research had found its entry points): with `Auto Aim`
  on for the device in use (the mouse's off by default, the pad's on) and the weapon's
  `m_bUseAimAssist_Mouse` / `_Gamepad`, every hit region of every character not down (his
  friends passed over: `m_bDisableAssistForFriendlyPawns`, a faction allied to his) and every
  object of interest (`m_ObjectsOfInterest`, matched by tweak along its fallbacks, else by class:
  a tallboy's tank, whale oil tanks, river krusts, thrown whiskey bottles, rats, small props) is
  weighed: its box put on the screen, the crosshair must fall within its half extent plus its
  window (`m_fAimAssist_MaxSize_Horiz` / `_Vert`, pixels of 1280 x 720, times the strength and,
  past `m_fDistanceToReduce`, `m_fAimAssistWindowScale`), within the reach across the ground
  (`m_fMaxAimAssistDistance`, the struct's 2000 uu for the crossbow, times `Attribute_Range`) and
  in sight. The least score ((`m_fAimAssistAngleWeight` x angle / `m_fMaxAimAssistAngle` +
  `m_fAimAssistDistWeight` x distance / reach) x `m_fPriorityWeightScale`) wins: shots go for its
  point before they stray, and the HUD's crosshair slides onto it at the HUD tweak's
  `m_fCrosshairInterpolationSpeed` (back to the middle without one). Zoomed, the zoomed groups
  are used, which Corvo's weapons leave empty. The characters' region boxes are this rewrite's
  (cut as its shots tell head, body and legs apart; the original's are its physics bodies).
  The aim's friction (the menu's `Aim Assist`), as `DishonoredPlayerInput`'s tick does it
  (0x00ABDD90): with the option on for the device, zoomed (Corvo's `m_bUseAimFriction_Zoomed`),
  or unzoomed when `m_bUseAimFriction_NonZoomed` is set or the device's auto aim is off (so with
  the mouse's defaults, friction on and auto aim off, it also works unzoomed), over a hostile
  character the turn and the look up are multiplied by `m_fFrictionMult_Horiz` 0.4 and `_Vert`
  0.5 over the strength (the option / 100, as its settings listener stores it, 0x00ABD610): at
  100, 0.4 and 0.5; at 50, 0.8 and 1. The original's division would quicken the look under 40
  and divide by zero at 0; here it stops at no slowing. `DH_AIM_LOG=1` logs the
  choices, the shots' turn and the friction (`=2`: what is weighed). Script: `face NAME DY YAW`
  turns the view YAW degrees off a character.
- **What the guns and blades show** (`impacts.rs`): the pistol's flash at its muzzle (the gun's
  `Spitfire` socket, `DisTweaks_FirePistol.m_MuzzleSocketName`; `Ps_PlayerPistol_StdMuzzle_01`
  drawn with the hands) and its tracer off from there (`Ps_Pistol_StdTracer_01`); the crossbow's
  at its `Ps_Muzzle_Socket` (`Ps_CrossBowMuzzle`); a burning bolt's trail
  (`Flare_Bolt_Trail`), a thrown grenade's (`Ps_Grenade_Trail`) and chokedust's. Where a
  bullet, bolt, sleep dart or burning bolt strikes, the contact system's particles for it on
  that surface (`Dis_ContactSystem`'s intersections, cooked as `contact_fx`: splinters off
  wood, sparks off metal and stone, a splash in water, blood from a body; the plain
  environment's where a surface has none of its own), turned out of the surface; blades meeting
  in a block or parry spark (its sword on sword).
- **Head bob** (`arms.rs`): the original's `DisAnimNodeBlendByHeadBob` — as Corvo walks, runs,
  sprints or sneaks, `Ply_Head_Locomotion_as`' additive head clips for the pace
  (`ADD_Head_<Walk|Run|Sprint|Sneak><N|S|W|E>`, blended by the way he goes, in step with his
  stride; `ADD_Head_Mantle_Low` through a mantle, `ADD_Head_Rope_Climb` on a chain) move
  camera_jnt and the view goes with it, scaled by `Head Bob Amount`; his arms keep to his body.
  The arms' own clips move the view the same way, as the original's camera has it (roshan's
  r614/blink research decoded it): it sits where the animated camera_jnt is and takes
  `DishonoredPlayerCamera.m_RollAmount` (0.7) of its turn from its rest pose. The view looks
  down to 85 degrees and up to 90 (`DisTweaks_PlayerPawn_Camera`'s `m_fMinViewPitch` /
  `m_fMaxViewPitch`, held a hair short of straight up); before, 86 either way. The clips seen so
  far move it little (about 4 cm in the idle, 5 cm through a mantle). The arms aren't held
  rigid to the view either: the look controls turn each collarbone by its hand's item's
  `m_ArmPitch_OffsetKeys` for the view's pitch, eased between the keys by a cosine (the sword,
  the powers, grenades and the Heart: the hand 10 degrees higher looking straight down, 15
  lower looking straight up, nothing within 10 degrees of level; the pistol and crossbow 2 and
  3), as roshan's research decoded them. Holding Blink, the left hand comes up
  (`Powers_Cast_Blink_In`, the Mark glowing) and holds (`_Loop`) while the marker shows; let go,
  the cast (`_Out`) plays. Changing what it holds: from a power to a power, the Mark's switch
  (`Powers_Switch`); a gadget taken up or put away (or a power from or to the empty hand), the
  hand goes down with the old (`Gadgets_Ready_Unequip`, `Powers_Ready_Unequip`) and comes up with
  the new once it is down (`Gadgets_Ready_Equip`, `Powers_Ready_Equip`), the pistol or crossbow
  changing hands out of sight. The pistol and crossbow have a hold of their own, `Ply_Guns_as` (their
  tweaks' `m_PawnItemAnimSets`): idle, walk, sprint, leap, landing, taking up, putting away, and the
  sword's slashes (`Guns_Idle`, `Guns_Walk`, `Guns_Ready_Equip`...), the back of the hand up and the
  barrel ahead, as in a capture of the original. Before, the set was never cooked, and both lay in the
  gadgets' open palm, pointing up. (What they hang from, `handAttachment_L_jnt`, is held as the
  sword's idle turns it, our reading: the guns' idle and walk don't key it, and on the move the body's
  clip turned the gun out of the hand. Daud's wristbow keeps its own idle. Maps cooked before need
  cooking again for it.) The left hand's clips (casts, throws, the guns) move the left arm
  alone, as the original's arm tree filters them (`LeftArmFilter`, from `Collarbone_L_Jnt`);
  the sword arm keeps its own pose. On the move, the hand with a power or gadget has its own
  walk, sprint and leap (`Powers_Walk`, `Powers_Jump`, `Gadgets_Walk`, `Gadgets_Sprint`,
  `Gadgets_Jump`), its take-off and its landing (`Powers_JumpIn`, `_JumpLandSmall`,
  `Gadgets_JumpIn`, `_JumpLandSmall`). It keeps to the same part of its cycle as the body's clip, as a UE3 sync
  group does. Crouched or still, it idles. As the sword slashes, it goes with the blow
  (`Powers_SwordSlash_Right` / `_Left`, `Gadgets_SwordSlash_*`). A grenade cooks with the hand drawn back
  (`Gadgets_Grenade_Cooking_In`, `_Idle`), is thrown (`Gadgets_Grenade_Deploy`, out of the hand
  half way through), and the next is taken from the belt (`_Reload`), or with none left the hand
  comes back empty (`_OutOfAmmo`).
- **Speakers who must see each other** (`DisConv_Speaker`'s `m_bMustHaveLOS`, 0x00CB67D0: eight
  conversations at the Boyles' party): one doesn't start while a wall stands between its own speaker
  and that one. Before, it wasn't read, and guests on different floors could begin one. Seen in the
  party's log: guests side by side are in sight, those a floor apart or across the house are not.
- **Bodies whose spawner names no pose** (`m_bSpawnDead` without `m_DeadPoseAnimName`: 34 spawners):
  they come in dead, or out cold where it says so (`m_bTreatAsKnockedOut`), lying as the dead of their
  kind do. Before, one without a pose came in alive unless its type was a corpse's: in Timsh's streets
  Thalia's guard James stood up beside the thugs questioning her and cut them down, breaking off that
  scene 0.6 s in. He lies dead there now and the scene plays on; so do four wolfhounds in the
  Overseers' kennel, and two guards at the Hound Pits lie unconscious.
- **Bodies still to be found** (`m_bSpawnDead_AlreadyHandled` false; the class's own, true, has the
  guards pass a placed body by): on the bridge, in the slaughterhouse and in Slackjaw's streets a few
  bodies lying there from the start count as any other for whoever comes upon them. Before, none did.
  Tried with one of the bridge's laid on a guard's round: marked so, he finds it from 4.9 m; marked as
  handled, he walks past it.
- **Weepers' idle gestures** (`DisTweaks_AISubProcess_AmbientAnims` of their own behaviours): on their
  rounds one every 5 to 10 s, standing weeping every 0 to 2 s, and a grave hound every 20 to 40 s,
  where the others wait 30 to 60. Before, only the armed made any, so a weeper never did. In a
  minute in the flooded streets two weepers and an infected thug by Corvo made 20 between them.
- **Everyone stands on the ground**: a character's mesh hangs from the centre of its own capsule
  (`m_fCylinderHalfHeight`: a tallboy's 320 uu, a man's 96, most women's 89, Emily's 73, a hound's
  55), so its skeleton's lowest point is its floor. Before, all hung from a man's 0.97 m: tallboys
  stood 2.2 m deep in the ground, their claws and the ends of their stilts buried, and hounds hung
  0.4 m in the air. Seen at the flooded gate (tallboys), in the Overseers' back yard (a hound) and
  outside the Golden Cat (a courtesan, a guard, his body carried); Emily, who would have hung 24 cm
  up, stands on the boards at the lighthouse.
- **Hounds are hit where they are**: a hound's body to hit is its own 1.1 m
  (`m_fCylinderHalfHeight` 55 uu), and its flank counts as its body. Before, it had a man's: a bolt
  1.7 m over the ground, well above its back, killed it, and one in its side counted as a leg's or
  an arm's, 15 at most. Its width is still a man's 34 cm, not its own 50.
- **A tallboy's rider** is a man 5 m up (his `head_jnt` against a man's), and has a body to hit
  there: bolts and bullets find him, his head and limbs told apart as a man's. Before, only the
  lowest 1.9 m of a tallboy could be hit, and a bolt at the rider passed through him. At the Hound
  Pits three bolts took 40 (he was unaware), 20, and, at his head, his life. Everyone's eyes are
  now at the height of their own head: a tallboy's 6.7 m up, not 1.7, a hound's and Emily's lower
  than a man's. His arrows leave from his hands, 6.5 m up, not from 3 m among the stilts (one took
  22 of Corvo's health from 11.5 m), and his awareness marker stands over his head. A blast is
  measured to the nearer of his two bodies: one 1.2 m from the rider did 0.4 of its damage before,
  counted from the stilts, and does all of it now. Clouds of acid and choke dust, and the bolts of
  traps, watchtowers and other tallboys, are measured the same way, not yet tried in game. Falling
  onto one, Corvo assassinates the rider, as he does a man: before, the drop looked for a man's
  crown among the stilts and found none. There is no drop clip of a tallboy's own in the maps
  looked at, so he falls limp. From the ground the sword and the choke hold no longer reach him:
  before, one slash at the stilts assassinated him. Off balance, down or open, he can still be
  finished from there (our reading of when; the data has fatalities of his own, front and back).
  Possessing one (his settings are any man's), Corvo aims at the rider and sees from the rider's
  eyes; before, he had to aim among the stilts, and saw from a man's height.
- **A tallboy's tread** (`m_iFootfallDamage` 10, `m_fFootfallDamageRadius` 50 uu, which no other
  character has): a stilt coming down within 50 cm of Corvo's body takes 10 of his health. Before,
  it did nothing. With him put in one's way again and again, 7 of 18 steps landed on him, and
  killed him. Only Corvo is hurt so far, not others underfoot.
- **Assassins' bolts fly**: a bolt from the wrist bow crosses the air at 40 m/s
  (`Twk_Inv_AssassinHand`'s `m_fProjectileSpeed`, 4000 uu/s), falls as Corvo's do, and hurts whom it
  meets first: Corvo, another in its way, or no one, standing in the wall by its head for him to take
  (`Twk_Proj_Arrow`'s `m_bCanRecoverAmmoInEnvironment`). One meant to hit
  is aimed where he will be, one meant to miss turned aside up to 50 degrees
  (`m_fCheatAngleDeviation`). Before, the hit was settled as it was loosed, and only a coloured
  line showed. With Corvo stepping to and fro among them, 8 were loosed and 5 meant to hit: 3 struck
  him, one another assassin, one the wall he had left. Each bow's own speed and angle are cooked
  (Daud's lieutenant's misses turn aside up to 75 degrees: from the data, not yet seen in game). The
  shot sounds once, by its clip (`AI_Assassin_Ranged_Attack_Fire`); before, the tallboys' bow
  sounded over it.
- **No held conversation with a speaker on the alert**: one that holds its speakers (`m_bIsBlocking`,
  918 of the 5883) doesn't start while one of them is fighting, searching or in fear, but for the 38
  that say they may (`m_bCanStartDuringEnemyAwareness`, now cooked, 35 of them holding ones). It is
  the behaviours' own answer (0x00AE4BC0, decoded for this rewrite): 34 of them refuse, those of
  idling, patrolling and guarding don't. One refused is dropped, as the original drops it, for the
  scripts to ask again. Before, it began whatever its speakers were doing. In the slaughterhouse's
  yard an elite guard's talk with a butcher starts with him on his rounds, and not with him alarmed
  by a blast; in Timsh's streets a thug already fighting is refused one and begins the next, which is
  flagged. The original's finer cases (a character following, going somewhere by script, or in a
  scene) are not told apart yet.
- **Guards at their posts turn to who comes near** (`DisSeqAct_AIGuard`'s `m_fGuardAwarenessRadius`:
  5 m, 8 for the distillery's; `DisBehaviorGuard`, 0x00AF2682, decoded for this rewrite): one he has
  noticed within it has a guard's attention for 3 s (`m_fAttentionSpan`), and again while they stay.
  He warns them off as he turns (`DDH_PATROL_PROXIMITY_WARNING`, line 17: of the 88 places in the
  game that ask a character for a line, this alone asks for it), each time anew: 18 warnings in a
  minute with Corvo standing by him, the hook's own refire being 1 s. It was said at the edge of
  forbidden zones before, a wrong guess of ours, now gone. Here only Corvo is heeded, not others.
  Before, a guard sent to a point
  on the floor never counted as come to it, his own middle being a metre above, and turned to no
  one: by the Tower's terrace one only moved his head as Corvo went from one side of him to the
  other, and now turns to him. The radius is kept in saves: after loading one he still does.
- **Every pickup its own sound** (its tweak's `m_pPickupSoundEvent`, now cooked; 4616 of the 4617 in
  the maps name one): a painting, a map, a bone charm and a book each sound as themselves, a cider is
  drunk aloud. Before, a sound went by the kind of thing: a painting chinked like coins, a bone charm
  had the common sound, and a note only its page opening. Heard in the log with a painting, a cider,
  a pouch, two notes and a bone charm.
- **Bolts stand out of what they strike**: a bolt's model (`Crossbows.bolt_01`, 0.445 m, forward from
  its tail) is set with its head 8 cm in (our reading of how deep). Before, its tail was set where it
  struck and the whole of it was sunk in: at the Hound Pits the prompt offered a bolt to pick up from
  a pillar where none was to be seen. Corvo's, the assassins' and the scripts' alike.
- **The scripts' bolts** (`DisSeqAct_FireProjectile`: its `m_fProjectileSpeed`, 50 m/s where it says
  nothing, and `m_fProjectileDamage`) fly from their source to their target and stay where they
  strike, in the dead as well. The flooded streets shoot eight as they start, into the overseers
  the whalers left: seven now stand in the bodies and one in the floor by another. Before, all
  that showed was a coloured line. The one grenade, in Daud's base, is thrown at its own 7 m/s with
  the common grenade's fuse and blast (`Twk_Proj_Grenade`): set off by hand, it cleared the fence
  and burst in the water behind. Not seen in game: Slackjaw's streets' three and the sewer's flare.
  Corvo may pick these bolts up (`m_bCanRecoverAmmoInBodies`, `m_bCanRecoverAmmoInEnvironment`):
  he took one out of an overseer, and with a full quiver was told he can't carry more. They are
  fixed to the body they stand in, as his own are.
- **Glances of their own** (`DisTweaks_AISubProcess_FleetingGaze`, now read from each behaviour of a
  character's brain): on their rounds the suspicious, Slackjaw's men among them, look at Corvo from
  up to 20 m and 120 degrees off for 8 to 15 s, 1 to 3 s apart, and the friendly, Emily among them,
  from up to 10 m for 5 to 8 s. Before, all had the common 5 m, 80 degrees and 1.5 to 3 s. The wait
  is counted from a glance's end (our reading: the suspicious's would make no sense otherwise). In
  45 s in the distillery four thugs made 12, from 3.7 to 15.7 m; the friendly ones' are from the
  data alone, not yet seen in game.
- **Characters' own room and nerve**: weepers keep 15 cm about them and hounds 25 as they walk
  (their own `m_fAvoidanceDefaultRadius`), where the others keep 10; and Daud's lieutenant chokes on
  choke dust for 1 s (`m_fSmokeGrenadeStunTime`), not the others' 4. Before, all had the common
  values. The room was seen in the log, in the Overseers' back yard and the flooded streets; the
  lieutenant's second in the slaughterhouse, by a butcher's four.
- **How near a character opens a door**: all 222 doors' tweaks have 2.2 m to open one
  (`m_fNPCClosenessToOpen`) and keep it open while a character is within 5 m
  (`m_fNPCClosenessToNotClose`). Before, the class's own 2 and 4 m were used, which no door keeps;
  Corvo's 4 m is the class's, and stays.
- **"Talk" only where there is something to say**: the prompt shows on a character only while its
  "player used" hook leads on to a conversation that can be had now, or to something for the scripts
  (our reading; a branch counts where any of its ways does). Before, having the hook was enough: at
  the Golden Cat it stayed on the art dealer after his death in the chair, which the scripts stage
  with him still alive, and on the Madam before she has any words for Corvo, and using it did nothing.
- **Blades put away to begin with**: a character with a holster starts with its sword in it, and draws
  it once roused. Before, it started with it in hand and sheathed it in its first moments, which one
  taken up by a scene as it came never got to do: Martin knelt locked in the pillory with his sword in
  his fist. It now hangs at his belt; an Overseer who sees Corvo draws his as before.
- **The scripts' lens effects come up and go over their times** (`DisSeqAct_SpawnCameraLensEffect`'s
  `m_fLoopingBlendInTime` and `m_fLoopingBlendOutTime`, linked on the Hound Pits' and the Flooded
  District's sickness): the effect's strength rises to whole over the one and, told to stop, falls to
  none over the other (0x009EA870), taken as each particle's opacity (our reading); with no time, at
  once. Before, neither was read: it came on whole, and its last particles ran out. Seen in the log at
  the Hound Pits: up in 0.7 s, gone in 1.0 s.
- **Corners at a landing's edge**: a character on its path turns for the next corner half a metre short
  of one only where the straight way on stays on the navigation mesh; elsewhere it goes right up to
  it, or on after 0.6 s if it can't. Before, it always turned early: in the Tower's yard a guard sent
  running to his post ran off the landing's inside corner into the gap beside the catwalk and stood
  there, 3.9 m short. He now gets there.
- **How a scripted follow ends** (`DisSeqAct_AIDoFollow`: six of the maps' 46 have something wired to
  it): told to stop, one who was following tells its op "Aborted"; one whose leader is killed or
  knocked out follows no more and tells it "Failed" (our reading, from what the maps wire there).
  Before, only "Out" ever came: with the general killed in Timsh's estate, the soldier following him
  never went back to his patrol, as he now does. Saves keep whom each follows, and who always knows
  where Corvo is (`DisSeqAct_AIPsychicAttention`); before, both were lost on loading. Saved while the
  soldier followed him and loaded, the general's death still sends the soldier back. They keep too the
  post a character was given (`DisSeqAct_AIGuard`), the arms it was given or lost, its brain's flags
  and whether it turns to ash; before, each was as its spawner made it once more. Seen with the
  general's post in Timsh's estate and a disarmed worker in the slaughterhouse. Triggers attached to a
  character (18 ops, most of them on being looked at) or to what a scene moves stay attached; before,
  they were left where the level put them. The scripts' own state now keeps how low a character's
  health may go (`DisSeqAct_LimitPawnMinHealth`), the scenes its conversations wait on, which of them
  are breaking off or were walked away from, pins pulled ahead of their scene, what is highlighted
  and whether Corvo's hands are held. Before, a load forgot them: a script's blow could kill one it
  was meant to spare, and a conversation went on without its scene. Seen in Draper's sewers, where
  one such limit and two waiting conversations come through a load as they were. Characters marked to
  vanish once out of sight (`DisSeqAct_NPCMarkForVanish`: 55 ops in 18 maps) keep their mark and how
  long they have been unseen; before, a load left them there for good. Seen in the slaughterhouse: one
  saved a second into it is gone after loading. Those told to keep their eyes on someone
  (`DisSeqAct_NPCTrackTarget`: 124 ops) go on doing so, seen in the slaughterhouse's yard; before, a
  load ended it. Dialogue branches keep whose turn it is, and timed
  ones when they last led somewhere, so a load no longer starts their lines over.
- **Characters the scripts take everything from** (`DisSeqAct_RemoveInventoryItem` of
  `DishonoredInventoryItem`, the base of all items: two workers in the slaughterhouse) lose their
  sword and gun. Before, only a weapon named by its own class was taken, and they stayed armed.
- **The bone a scripted look follows** (`DisSeqAct_PlayerTrackTarget`'s `m_TrackedBone`: 4 of its 29
  uses, `head_jnt`): the view turns to that bone of a character, wherever his pose has it. Before, it
  turned to a set height above his middle: as Coldridge's other assassin arrives by the sewer, that
  was 38 cm above his head.
- **Scenes that go on from where the last left off** (`bNoResetOnRewind` with `bRewindOnPlay`:
  Coldridge's cell doors, opened by one scene and shut by another): their moves start from where the
  door now is, also after a save is loaded. Before, they started from where the level put it: the
  shutting scene, whose first key is the open door's place, had it shut at once and then slide 1.49 m
  past its frame. Opened, shut and opened again it now ends where it should each time, and so does one
  saved open, loaded and shut.
- **The scripts' damage round a point** (`SeqAct_ModifyHealth`'s `bRadial`, `Radius`, `bFalloff`: one
  trap in Draper's sewers): nothing past its radius from its instigator, and less the further off
  within it, evenly (our reading). Before, it took its whole 40 wherever Corvo touched it; 1.24 m from
  its middle it now takes 24. Its trigger rides the fan's blade (`SeqAct_AttachToActor`, the one touch
  trigger on something a scene moves), and goes with it as it breaks loose and flies down the tunnel;
  before, only triggers on characters went with them, and this one stayed at the fan.
- **The scripts' severed limbs** (`DisSeqAct_SeverLimb`): one whose piece is to be hidden
  (`m_bHideLimb`) is cut as an eaten one is, gone from the body with nothing left beside it. The body
  the hounds had in the Overseers' kennel (there only if an earlier choice put it there) lacks its
  forearm and its head, and only its lower leg lies by it; before, all three did. One marked eaten
  (`m_bShowEat`, all three of these) bleeds as what rats have been at does (`m_bUseWhenEaten`),
  whether or not its piece is hidden; before, hidden was taken for eaten, and the leg bled as from a
  blade.
- **Hints shown once** (`DisSeqAct_SetTutorialMessage`'s `m_bShowOnce`, the Outsider's dream's and the
  Thief trial's): seen, they don't come up again, in a loaded game either; before, each of the three
  places that ask for them brought them back.
- **Beheadings and severed limbs** (`gore.rs`): a finisher is a beheading now and then
  (`m_HeadChop`, `m_fBeheadRandomChance` 25%: `Sword_Ready_Fatality_Behead_A/B_Master` with the
  victim's `Generic_Fatality_Behead_*_Slave`); the victim's clip cuts at its
  `DishonoredNotify_SeverLimb` (`neck_jnt`): the body and the falling head (a physics piece
  pushed along the bone) each take the mesh's dismemberment LOD (the last, its sections the
  mesh's `m_MaterialsToBodyParts`: whose piece, which cut, a cap shown once cut), so both show
  their stump's cap; `SLInfo_Default`'s blood plays at `Gore_Neck` and `Gore_Head`, and lands on
  the lens nearby (`blood_heavy`). Cuts are saved. The piece's push (its `m_fImpulse`) is at the
  world's scale, a hundredth of a metre to the unit (before, at 1.905 cm, nearly twice as hard).
- **Blood pools and decals** (`blood.rs`, `decals.rs`): a body lying still bleeds a pool on
  the floor under one of its bones (its `m_pBodyTweaks`' `m_BloodDecal`: `Splat_01/02/03_INST`
  at random, under `spine_3_jnt`, `spine_1_jnt` or `head_jnt`, drawn with the original splat
  shader), spreading from 20 to 200 uu a unit every 0.05 s (`DCL_STRETCH`), no further than the
  floor lies level round it (ours lies flat where the original's projects); none in water or for
  those burnt to ash. The level's dead (`Pwn_Dead*`) and a saved game's bodies, lying still from
  the start, have bled already. The contact system's decals mark the world too
  (`DisContactSub_Decal`): a pistol bullet leaves its 8 uu hole (`Bullet` x `Environment`:
  `Bullet_Impact_Metal_01_INST`; wood, metal and glass have their own decals, which never draw),
  and a dead body that strikes the world faster than 750 uu/s leaves a 150 uu blood splatter
  there, along the way it came (`Corpse` x `Environment`: `blood_splatter_decal_INST`). A dead
  body's contacts (`DishonoredNPCPawn.m_CorpseContactPhysicsInfo`: from 50 uu/s, one every
  0.3 s) also thud (`Snd_Phys_Flesh_Generic`) and, from 200 uu/s, make a whisper the AI hear;
  the knocked out (`SleepingBody`) fall silent. As roshan's r614/blink research decoded
  `DishonoredDecalComponent` and `DisDecalManager`, only a decal with `m_Materials` draws, at
  most ten are live (a new one takes the place of the first unseen for 0.2 s, else there's
  none), and a grown one goes once unseen for its 10 s lifetime. Ours lie flat on the
  surface where the original's project on what's there.
- **Character LODs** (`npc.rs` `model_details`): the skinned meshes' lesser LODs are cooked
  (each `FStaticLODModel` read as the first) and shown with distance as UE3 picks them: LOD n
  once its `LODInfo.DisplayFactor` exceeds the screen radius / 320 (about 24 m for a guard at
  1080p; the swarms' rats too), on `Model Details` Normal; High keeps the best.
- **NPC finishers and stomps** (`npc.rs` `npc_finishers`): a sword-carrying NPC's killing blow
  on a foe of another faction (guards against weepers, thugs, assassins) is its sword's NPC
  fatality (`DisTweaks_NPCFatality`, `m_fChanceOfFatality` 1, `DisNPCAnim_NPCFatality`: the
  frontal impale), the killer playing `Generic_NpcVsNpc_FatalityStrike` and the victim, set by
  its clip's `anchor_jnt`, `Generic_NpcVsNpc_FatalityDeath`; among its other blows, now and then
  the stomp (`DisTweaks_NPCStomp`, `DisNPCAnim_NPCStomp`: `DisNPCAnimDefinitions`' pair
  `Generic_NpcVsNpc_FatalityKick` over the foe's `..._FatalityKicked`, a bash for the blow's
  damage).
- **Breath** (`breath.rs`): sprinting winds Corvo (`DisTweaks_PlayerPawn` breathlessness: Corvo's
  `m_fBreathlessnessSpeedSprint` 0.03 a second, `m_fBreathRegainSpeed` 0.08); his panting
  (`Snd_P_Sprint_Breath`) plays while it rises and his catching his breath
  (`Snd_P_Sprint_Breath_Stop`) while it falls; how winded he is sets the game parameter
  `m_BreathlessnessRTPC` (`Player_Sprint_Breath`), whose curves on both give their volume
  (silent until a fifth winded) and pitch (-250 to +50 cents), and his head heaves with
  `ADD_Head_OutOfbreath`.
- **RTPC curves** (`dhcook::audio` `RtpcCurve`, `audio.rs` `Rtpcs`): every sound object's
  `InitialRTPC` curves are cooked (the NodeBaseParams read through: effects, bus, the property
  bundles, positioning — 2D's panner, 3D's type, attenuation, spatialization, a path's vertices
  and playlist —, the advanced settings and states; 12,716 of 12,756 sounds and every container),
  those of a played object's ancestors with them, and evaluated as Wwise does (its curve
  shapes; a dB-scaled volume curve's values in its editor's amplitude space over -96.3..0). The
  game parameters the game sets drive them: `Player_Sprint_Breath`, and `TimeDilation` — on 225
  objects, the pitch an octave down as time halves —, set for each sound as `UDisAkComponent`
  does: the world's time scale for the world's sounds (Bend Time, slow motion), Corvo's for his
  own.
- **Sound output and Speaker Configuration** (`speakers.rs`): the sounds play on an output opened
  for `PSI_AudioPC_SpeakerConfiguration` — Auto (the device's own layout), Stereo, or 5.1 (six
  channels, FL FR FC LFE BL BR; the system downmixes it where it has fewer) — each through a
  panner that sets a world sound among the speakers by its direction from the listener (pairwise
  constant power between the speakers about it, as Wwise's 3D positioning: the front pair and
  the surrounds), spreading over them all within 1.5 m, and plays a screen sound on the front
  pair; changing it reopens the output and starts again what was sounding. Spoken lines duck
  one another as the original's conversation manager has them (roshan's r614/blink research):
  the dominant line (the nearest within 40 % of its reach; one heard everywhere above all) keeps
  its volume and the others fall to 30 %, blended at 5 a second. Pausing the game
  pauses what was sounding (the original's `Pause_All` / `Resume_All`), and so does the
  window going into the background: the world stands still until it comes back
  (`BaseEngine.ini` `bPauseOnLossOfFocus`; not in the scripted test runs).
- **Voices kept in hand** (`audio.rs`, `speakers.rs`):
  - **Playback limits.** Each sound object's Wwise playback limit (`AdvSettingsParams`:
    `u16MaxNumInstance`, `bIsGlobalLimit`, `bKillNewest`; its own, else the nearest ancestor's
    that sets one) is cooked and kept. Past it, the newest is refused or the oldest stopped,
    counted per game object or over all.
  - A clip's sound or a footstep sounds from whoever makes it, and a swarm's rats from the swarm,
    one object as their own actor's.
  - Without the limits a rat swarm piled up thousands of screams and steps (4,000 voices in a
    minute on Kaldwin's Bridge, the sound breaking up). Now about 40-75 voices sound there, the
    mixing taking an eighth of real time.
  - A one-shot beyond its reach isn't started, and a loop out of earshot pauses until heard
    again.
  - Short sounds (12 s at most) are decoded into memory once, off the main thread, so the audio
    thread no longer decodes Vorbis as they play.
  - Lost output device: when the device goes away (unplugged, switched, reset by Windows) the
    output opens again on the default device and restarts what was sounding, retrying every few
    seconds without one.
  - `DH_MUTE` plays nothing to the device (unattended test runs: the sounds still run, drained at
    their pace). `DH_AUDIO_LOG` reports the voices, the events sounding most and the mixing's
    share of real time.
- **The painterly debug branch** (`kuwahara.rs`): the post-process graph's `KOKuwa` /
  `KuwaHalfRes` / `KuwaFullRes` nodes, which the original shows only on its debug exec `KUWA`
  (`KuwaSwitch` off by default): on F4, the scene at half size through the original's 5 x 5
  Kuwahara shader (`FKuwaPixelShader5`, strength 0.9), back to full size through the 3 x 3
  (`FKuwaPixelShader3`, strength 2), as disassembled.
- **Light shafts** (`lightshafts.rs`): the maps' shaft-casting light (`bRenderLightShafts`: the
  sun of 26 maps, a point light on Kingsparrow) draws UE3's light shafts — the original's
  downsample, radial blur and apply shaders ported as disassembled (`dhtool global LightShaft`
  prints them): the occlusion (near things
  against the far within `OcclusionDepthRange`) darkens towards `OcclusionMaskDarkness`, the
  bloom near the light (over `BloomThreshold`, `BloomScale`) is drawn out towards it once and
  added tinted (`BloomTint`) where the scene is dark (`BloomScreenBlendThreshold`). `Light Shafts`
  turns them off. Before, they were drawn out twice, and
  whatever stood dark against the sun was lost in haze; measured on the original's title screen,
  the far water's share of it is 0.045 of white, 0.052 of it by one blur and 0.135 by two.
  - What feeds the shaders is the engine's too (its renderer, 0x00837480, and what it sets,
    0x00820300). The sun's shafts come from a point `TraceDistance` (1000 m) from the *world's*
    origin, as `UDirectionalLightComponent::GetPosition` has it; ours had it as far from the
    camera, and at the Golden Cat, 400 m out, they came from up to 20 degrees off. What isn't
    occluded is lit a little (by `1.5 - OcclusionMaskDarkness / 2`), and the shafts go on until the
    light is behind the camera. On the title screen the posts and the boat stood in twice the haze
    of the original's: 0.057 of white against 0.030, now 0.035.
  - A point light's (Kingsparrow's lamp) has a shader of its own
    (`TDownsampleLightShaftsPixelShader<TRUE>`): only what lies within a third of its radius of
    it blooms, what stands before it hides it, and it is gone at five radii.
- **Distortion** (`distort.rs`): UE3's own pass, before missing altogether. A translucent material may
  bend what is seen through it, and 550 of the game's 3,382 shader maps do: water, glass, hot air, the
  waves of Windblast, shockwaves and screams. Each has a shader that tells how far
  (`TDistortionMeshPixelShader`); they are added up against the scene's depth, and the scene, its
  translucent surfaces on it, is drawn again moved by that (`FDistortionApplyScreenPixelShader`), under
  the shafts, bloom and grading. Things under water waver, and Windblast is seen to go. `DH_NO_DISTORT`
  turns it off, `DH_SHOW_DISTORT` shows what is added up.
  - With it, what had been left out of the cook for want of it is drawn: the water running down the
    lighthouse's 55 windows, its walls and roof in the storm, the champagne and wine fountains at the
    Boyles', and the flocks of birds over nine maps.
- **Light on the backs of two-sided surfaces**: leaves, webs, cloth and papers are single sheets seen
  from either side, and the passes of the sun and the lamps turn the light over on the back
  (`TwoSidedSign`, which they multiply by; that it is -1 there is our reading, of its name and its
  use). Before, it was always 1, and a leaf with the sun behind it was as bright on the near side as
  on the far one: the trees outside Brigmore glowed against the sky. The light maps' passes don't
  read it.
- **Sunlight on what is translucent**: 958 water surfaces, decals, puddles and panes of glass have a
  shadow map of their own for the level's sun, as the walls have, and the original lights them
  through it. Ours left the sun off everything translucent. The Flooded District's water is brown
  where the sun falls on it, and on the title screen the near water no longer ends in a dark
  straight line: the sunlit part runs on to the jagged shadow it has in the original.
  The lamps light it as well (the translucency's own lighting, 0x00897D20: each light that isn't in the
  light map adds its pass over the surface, by the surface's alpha), 443 surfaces through shadow maps
  of their own, and so do muzzle flashes and blasts. Before, a puddle under a lamp was dark.
- **The colours the original's**: the level's colour LUT is baked with its own shader
  (`FArkPpDofLutBlenderPS`), but where D3D9 has its pixels, their middles on the whole numbers. Before,
  each was taken half a pixel on: red and green came out a half step brighter than they should, blue
  (told by the table's slice) not, and the whole game was a little green and yellow, its shadows most
  (a dark blue-grey of 35, 45, 47 shown as 45, 54, 46). Every map looks bluer and a little darker for
  it. The title screen's sky, city and water now measure within a few levels in 255 of the original's.
- **Painted vertex colours** (`OverrideVertexColors`): the colours a level paints on a mesh where
  it places it (its component's LOD data, after the light map: none, a vertex light map's samples
  or a texture light map's) are cooked with the instance and drawn on its own copy of the mesh, as
  the original shaders read them: the Tower's intro boats' foam trails (`IntroBoats_Foam_01`,
  whose opacity is the paint's red and green), the sewers' and Kingsparrow's water effects (13
  instances, all in the levels' FX). Before, they took the mesh's colours (white): the Tower's
  foam lay over the sea as an opaque sheet. `dhtool smcolors <pkg>` lists them.
- **Bloom parts** (`bloom.rs`), as the original renders them (its `BloomParts` pass,
  0x009251A0, after roshan's r614/blink research): no bright scene blooms, only surfaces whose
  material blooms (`MaterialInterface.bHasBloomPart`: lamps, sconces, lanterns). Those are drawn
  again with their shader map's own `TBloomPartMesh` shaders, translated like the base pass:
  what of them blooms (Arkane's `BloomColor` input; for the generic materials
  `E_Emissive x E_Emissive_Color x B_Bloom_Intensity`), LogLuv-encoded, against the scene's
  depth. That is reduced to a quarter of the size (`FBloomDownSamplePixelShader`: tinted by the
  level's `m_Tint x m_Scale`, less its threshold), blurred along x then y
  (`TBloomBlurPixelShader<5>`), and added after the fog, before the colour grading. Before, the
  grading bloomed everything bright. `DH_NO_BLOOM=1` turns it off.
- **The store as `UI_Shop` draws it** (`store.rs`): `PURCHASES` and `UPGRADES` tabs (the
  upgrades under `Weapon Upgrades` / `Equipment Upgrades`), the tilted cards four across with
  their price tags (red and crossed out when out of reach, padlocked while a prerequisite is
  missing), the chosen item's picture, `Owned:` count, cost and coins carried. An upgrade's
  purchase is asked first, as the shop's upgrades list marks its items `confirmationRequired`
  ("Do you want to buy Fast Reload for 400?", `PURCHASE` / `CANCEL` in the message box); the
  purchases tab's ammunition and elixirs go straight through. Its help bar (`purchase` /
  `upgrade`): `PURCHASE` or `PURCHASE UPGRADE` (locked on an empty list), `EXIT`.
- **The mission statistics as `UI_MissionStats` draws them** (`mission.rs`): the mission's
  illustration under Corvo and the shards, its name on the brush with its dark shadows, the
  statistics list (values, ticked boxes) turned with its section bands, and the things found
  (`FOUND`: runes, bone charms, shrines, paintings, coins with their icons, each out of how many
  the mission holds: its tweak's `m_MissionStatsMaxValues`). A kill counts among the civilians as
  the player statistics' tweak says (`Twk_PlayerStats.m_CivilianNPCInfo`: pawn tweaks coming down
  from `Pwn_Civ_Base`, not Lord Pendleton's nor the weepers', `Pwn_Weeper_Base`), else among the
  hostiles; before, any not against Corvo by its type was a civilian, so Admiral Havelock at the
  Lighthouse (a guard by his tweaks, of the conspiracy) showed as a civilian killed.
  `dhtool patch-gamedata DIR` brings the cooked game data up to this. When the mission's start is saved
  (`bReplayAvailable`), the help bar offers `REPLAY MISSION` beside `CONTINUE`: asked first
  (`t_Q_ReplayMission`, "Replaying a mission will overwrite previous autosaves. Continue?"),
  yes plays the mission's start again (`OnReplayMissionClicked`).
- **The help bar as `lib_dynamicHelpBar` draws it** (`helpbar.rs`): the actions at hand at the
  foot of the screen, each its key's icon as the PC shows it (`lib_A_Multi`... on their `PC`
  frame: Enter, Esc, Shift, Alt for A, B, X, Y) and its words in capitals, set from the right
  on the torn band (its ends and the middle tiled as wide as the entries), coming in from the
  right. Each entry is clickable; under the pointer its key whitens, it rises and a line is
  drawn under its words; an entry locked is dimmed. On the mission statistics, the main
  menu's missions, the new game's difficulties, the save and load lists, the options, the
  pause menu's tutorials (`READ TUTORIAL`, `BACK`), the journal's pages, the shops and the note
  reader.
- **The interface blends in gamma space, as Scaleform's does** (`gammaout.rs`,
  `vendor/bevy_ui_render`): the original draws its Flash movies over UE3's finished,
  gamma-encoded frame, so a translucent layer mixes the encoded values (a 90% dark veil leaves a
  tenth of the picture behind it). The player camera's frame is now HDR and put gamma-encoded as
  its last pass (after the grade, its effects, the anti-aliasing), the camera compositing in sRGB
  (`CompositingSpace::Srgb`); Bevy's UI renderer, vendored with one change, puts the interface's
  colours out gamma-encoded for such a camera (its nodes, text and images, and the Flash fills,
  meters and dials); the blit to the window decodes the result. The menus' veils, the journal's
  and pause screen's backings, the HUD's shades and the text's edges read as dark as the
  original's (before, blending in linear light, that veil left a third). The loading screen's and
  the movies' cameras composite so too.
- **Lists' scroll bars as `ScrollBarList` attaches them** (`scrollbar.rs`): a list whose items
  overrun its mask has the library's `lib_scrollBar` beside it (25 before the list, or the
  mask's width and 5 past, as the list's `_sbHAlignment` has it), its track as tall as the mask
  less an arrow, its arrows dark and bobbing at either end, and its lifter
  (`lib_LS_scroll_Multi`) as far along the track as the list has scrolled: the options' rows
  (keyboard mapping, user interface), the save and load list, the pause menu's tutorials, the
  video settings' resolutions, the journal's notes, bone charms and item cards, the shops'
  cards, the trials' gallery; and, following them as they scroll, the journal's objectives
  (left of the list) and a power's levels (right of their zone, `AnalogScrollView`) and a
  note's words (right of its mask, shown once they overrun it).
- **The gamepad as the original binds it** (`pad.rs`, `DefaultInput.ini`): the control scheme's
  buttons (`m_PadBindingSet1`..`4`) press what the keyboard's bindings would, Back opens the
  journal and Start the pause menu, the D-pad picks the pad's own shortcuts
  (`Dis_WheelShortcuts_GamepadSelect`), B and X drink the elixirs with the wheel open; the left
  stick pushed part way walks him, at the original's set speeds rather than in proportion to the
  push: up to 0.95 of the way `GroundSpeedWalk` (2 m/s), up to 0.45 `GroundSpeedSlowWalk` (1 m/s),
  sneaking at its share of those (`CrouchedPct`), with no sideways or backwards slowing while he
  walks and no sprint below 0.8 (the controller's flags, 0x00AAE610, as roshan's r614/blink
  research decoded them; before, a half push ran him at half his run in any stance, sideways
  multipliers and all), the right
  turns him as `DisTweaks_PlayerInput` has it (the turn's scale from 230 up to 700 while the
  stick is held full, rising 500 a second; the look up's 150; each times UE3's 100 a second in
  its rotation units), with its own sensitivities and inversion; the left stick's click sprints
  until he slows (`m_bUseSprintToggle_GamePad`, `m_fStopSprint_Threshold`), the lean button with
  the stick leans (`m_bLeanWithAnalogStick`), either stick points at the quick-access wheel's
  items (past `m_fStickDeadZone` 0.4, from 0.25 s after it opens, `m_fWheelInputDelay`, as
  roshan's r614/blink research read the native wheel). In the menus the pad steers as the arrows do (repeating while held), A acts, B and Start
  go back, the shoulders change tabs and the triggers sub tabs, X and Y are the help bar's extra
  buttons. Whichever was used last, pad or keyboard and mouse, the help bars' button icons
  follow (the libraries' `_Multi` icons' pad frame or their `PC` frame: `m_bUsingGamepad`).
- **The pad's rumble as the original's** (`rumble.rs`, with `Vibration` on): the original's
  `ForceFeedbackWaveform`s, cooked into the game data, drive the large and small motors at
  their amplitudes and in their samples' shapes (constant, rising, falling, the sine's quarters
  and half, noise), several at once at the strongest. Corvo's clips play theirs as their
  `AnimNotify_Rumble`s come (the pistol's and crossbow's shots, the powers' casts, a big
  landing, the choke, the blades locked and parried); the powers theirs by level as they are
  used (`m_RumbleAndShake`); the Heart's each beat (`m_Heartbeats`); a power refused for want
  of mana (`m_pDisabledPowerForceFeedback`); the quick-access wheel's each item pointed at
  (`m_pSelectionForceFeedback`); and the contact system's (`DisContactSub_Rumble`)
  for him struck by a blade or a thing thrown, his sword striking a body or a wall, the blades
  meeting, a rat's bite, and, within 20 m and 10 m, a tallboy's step and an explosion. Paused,
  the rumble stops. The level scripts' own play too (`SeqAct_ForceFeedback`, its waveform's
  samples cooked onto the op; Stop ends it): the Rothwild slaughterhouse's machines and blasts
  shaking the pad. Before, the op did nothing.
- **The menus' sounds as the movies ask for them** (`SoundHandler.PlaySound` through the
  `Default` sound theme, `UISoundTheme_Common` and the movies' own, to `Snd_UI_Ingame`): a
  move along a list (`UI_Move`; at its end `UI_Stop`, the lists going no further, as
  `SelectionHandler` leaves `_bSelectionLoop` unset), the pointer over a row, a setting changed
  (`UI_Change`; at its end `UI_Stop`: steppers and sliders stop there too, Left being off and
  Right on, a click or Enter still flipping and stepping round), an item chosen
  (`UI_Validation`; a locked one `UI_Failure`), back (`UI_Back`), the options' tabs
  (`UI_ChangeMainTab`, `UI_ChangeSubTab`), a restore (`UI_Reset`), a question's box opening
  (`UI_G_MsgBoxOpen`) and answered (`UI_Confirmation` / `UI_Back`), the title's key and the
  main menu coming up (`UI_M_PressStart`, `UI_M_OpenMainMenu`), the pause menu opening and
  closing (`UI_OpenScreen`, `UI_CloseScreen`) and the game over menu (`UI_GO_OpenGameOverMenu`).
- **Notes read as `UI_Note` shows them** (`notescreen.rs`): a note or book picked up opens over
  the blurred game on the dimmed, drifting backdrop — its title dark on the brush, its words in
  the scrolling field — and a location map in its frame; Escape (or its help bar's `CLOSE`)
  puts it away (it stays in the journal). The field (`_common.AnalogScrollView`, turned a degree with its mask) scrolls with
  the wheel (three lines a notch), the arrows / W S and Page Up / Down; the words are laid out
  once to learn their lines and shown a window of whole lines at a time, tilted as the
  original's (a turned node can't be clipped here: its overflow came out garbled), so the long
  books read to their end.
- **Tutorial notes and the pause menu's tutorials** (`tutorials.rs`, `helpscreen.rs`): the
  level scripts hand a tutorial over with a pickup (`DisSeqAct_GivePickup` of a
  `DisTweaks_AbstractItemPickupNote`: its `m_TutorialNote`, an `EDisTutorialNote`) and put up
  their message to read it ("Press J to view the Combat Tutorial"); the blueprints and the
  rewire tool bring their own (`DisAbstractItem`'s `m_TutorialNote`); his second rune brings
  the powers' (`DTN_PlayYourWay_Powers`, as the HUD's pickup gives it once its
  `m_NumRunesPickedUp`, kept in saves, passes one, while the systemic tutorials are on).
  While the message is up (`m_fTutorialDuration`, 10 s) the journal's key reads it as
  `UI_Note` shows it, its
  tutorial page (`n_Tutorial`): the note's content at its label (`DisGFxMoviePlayerNote`'s
  `m_TutorialNotes`: its name and pictures' package), its pictures from `UI_Tuto_*`
  (`tuto_<note>_<n>`, the keyboard's where there is one, a pad in use the pad's) loaded into
  its `img<n>` in place of their stand-ins, its words (`t_tuto_<note>_<n>`, the keyboard's own
  or the pad's, `_gamepad`, with the converter's `$DPad$`, `$LShoulder$`... as their icons) in
  its fields with the keys bound, its title (`t_tuto_<note>_title`) on the brush. Each is kept: the pause menu's
  TUTORIALS (`t_Help`) lists them as `UI_PauseMenu` draws its `p_tuto_screen` over the pause
  backdrop (a `p_tuto_list_item` each, the chosen one `over`), and choosing one reads it again;
  Escape goes back to the list. `tutnote DTN_NAME` hands one over in test scripts.
- **The game's own tutorials** (`tutorials.rs`): Corvo's tutorial trackers
  (`DishonoredPlayerPawn`'s `m_TutorialTrackers`, `ETutorialTracker`), as the exe raises
  them into the HUD's tutorial stack, with their numbers and words from his pawn tweak:
  blows he might have blocked landing twice in a row (`m_BlockMissThreshold`) bring up "Press
  and hold Ctrl to block melee attacks" until he blocks; four plain blocks in a row
  (`m_PerfectBlockMissThreshold`) the perfect block's line, until a perfect one. The first
  elixir of each kind brings "Press R to drink a Health potion" (`..._PC`), and health or mana
  brought under 10 (`m_TutorialElixirThreshold`) with one in hand "Your Health is Low...". The
  first movable picked up that is not a whale oil tank brings the throw's line. Two things
  on the wheel (`m_TutorialWheelItemCountThreshold`) bring its line and, in the tutorial
  window, its note to read (`DTN_Wheel`). An enemy under the crosshair over 3 m below and
  within 10 m brings the drop assassination's note (`DTN_DropAssassination`). An enemy
  fighting within 5 m brings the perfect block's note (`DTN_PerfectBlock`) a second later,
  and his first perfect block brings the counter-attack's (`DTN_CounterAttack`). The music
  box's tune stopping his powers holds "Disoriented by Overseer Device--Magic Will Not Work!"
  up while it lasts. The level scripts switch trackers off and on (`DisSeqAct_ToggleTutorial`'s
  `m_AffectedTutorials`: the Hound Pits' assault, the bridge, the Flooded District), and the
  dream holds them all back; the tutorials option turns them away. `DH_TUTORIAL_LOG=1` logs
  each.
- **The menus' questions and the saving icon as `UI_Global` draws them** (`msgbox.rs`,
  `globalui.rs`): overwriting a save, loading one, leaving for the main menu or Windows,
  starting a new game over autosaves and restoring a category's settings ask first with the
  original words (`t_Q_SaveGame`, `t_Q_LoadGame`, `t_Q_BackToMainMenu`...) on the veiled
  message box with its YES / NO buttons; each save shows the turning gears
  (`g_SavingNotification`) in the corner.
- **Menus over the game blur and grey it** as the original's do (`m_bBlurGameWhileActive`:
  the journal, pause, store, mission statistics): `DisGlobalUIManager`'s `UI_Blur` (far blur
  0.9 from the eye, half desaturated) fades in and out over 0.2 s; the HUD and subtitles hide
  under them.
- **Audiographs**: the 55 punched cards (`DisAbstractItemAudioLog`) and the players that hold
  them (`DisAudioLogPlayer`, ~50 across the missions and the Hound Pits variants). "Use" pushes
  the card in (its `In`/`Loop`/`Out` sequences) and plays its recording: the speaker's
  `Dlg_AudioGraphs` blurbs (each `DisConv_Hook_PlayAudioLog` link's `m_iBlurbGUID` → Wwise
  event), one after another, with their words as subtitles and the player's hiss
  (`Snd_UI_Audiolog_Noise`) before and after; "Stop the audiograph" cuts it. Heard once, the
  card is filed in the journal's Logs under `AUDIOGRAPHS`, with its description and
  `PLAY AUDIOGRAPH` / `STOP AUDIOGRAPH` to replay it from there.
- **Things kept, and the triggers used with them.**
  - An abstract item that isn't money is now kept and counted by its name: the Heretic's Brand,
    Lady Boyle's invitation, Granny Rags' cameo, the rat viscera, Daud's whale eye and engine
    coil, the trials' statues and dolls. It shows in the pickup log with its journal picture.
    Before, each was taken as a handful of coins.
  - The 41 rewire tools lying about the levels (`RewireTool_AbsItm`, Daud's
    `DLC06_AbsItm_RewireTool`) and those his stores sell (`DLC06_Pckp_RewireTool`) are carried as
    the one kind of tool the security panels ask for. Before, the ones found were coins, and
    Daud's bought ones rewired nothing.
  - A trigger used with something carried (`DisTriggerAbstractItem`) is cooked with the item it
    asks for (`m_pRequiredItem`, `m_Quantity`), whether it takes it (`m_bRemoveFromInventory`),
    whether it starts on (`m_bEnabled`), and its words (its tweak's `m_InteractText`: "Heretic's
    Brand" over High Overseer Campbell). It can be used only while the scripts have it on
    (`SeqAct_Toggle`) and the item is carried. Before, Campbell's chair and Granny Rags' furnace
    could not be used at all. With the crosshair through its cylinder (its cooked reach) it is
    focused before what holds it: in The Brigmore Witches' opening, Daud's open chest offers
    "Equip Gear", not "Close" for its lid, which before kept the focus so the gear could never be
    taken and the mission stood there.
- **Piero's Spiritual Remedies laid about the levels** (`DisElixirMana`, `Elixir_Mana_twk`: 117
  in the campaign, more in the stories and the trials) are cooked and taken. Before, only
  Sokolov's elixirs were, and mana remedies could only be bought or found in containers.
- **Bone charms** (the 29 originals, found at random, worn up to the slot count), **stores**
  (Piero's workshop, Griff) with the original items, prices and blueprint requirements.
Daud's stories have their own (`DLC06_Twk_GlobalStore` before each Knife of Dunwall mission,
`DLC07_Twk_GlobalStore` and the Drapers Ward's `DLC07_Twk_InWorldStore`): his ammunition by its
type (`m_AmmoRanges`), his upgrades (`dlc06_Upgrade_*`, `DLC06_Upgrd_*`: their attributes, as
Corvo's), and his favors, offered on their mission (`m_StoryReq`, against the scripts' story
flags as the store opens) and setting theirs once bought (`m_StoryOnPurchase`: the safe code,
the stolen rune, the silent sabotage...). Each story's maps run its own campaign scripts (its
whole-game package's, `DLC06_DishonoredGameFull_P`, `L_DLC07_GameFull_P`: the missions' ends,
statistics, stores and journeys), not Corvo's.
A store tells the script that opened it (`DisSeqAct_OpenCraftsmanStore`) what was bought (each
item's `m_OutputLinkOnPurchase`: Piero's brandy, Griff's diagrams, Daud's favors) and that it
was left ("Exit Store"). Before, it told nothing: Piero's shop tutorial never ended (no
autosave, no "go to sleep"), and Daud's store before a mission never let the mission begin.
Daud's favors have their own tab (`ShopListPanelWithTabs_DLC06`'s FAVORS: the three small
`lib_mTabs_tab_s`), bought with "Purchase Favor"; leaving his store before a mission says
"Start Mission" and asks first (`t_Q_ExitStore`, YES / NO). A card wholly past the list's mask
no longer draws its name squeezed under the list. (The store is left untouched while it has
nothing to tell: touched each frame, it kept the pause menu, which waits on a store just shut,
from ever opening.)
The story packs' own interface movies stand in for the game's on their maps (`UI_HUD_DLC07`,
`UI_MissionStats_DLC06/07`, `UI_PauseMenu_*`, `UI_Shop_*`, `UI_Journal_*`, `UI_Note_*`, cooked
with `cook-ui`; The Brigmore Witches' before The Knife of Dunwall's). A mission's statistics
are titled with its name (`DishonoredGameInfo.m_MissionNames` by its map's `m_MissionsGame`
entry, else its tweak's `m_MissionNumber`, which the stories count within themselves: "Choosing
Your Mark", not "L_DLC07_BaseIntro_P"; Coldridge's "A Stay of Execution For Lizzy", not Campbell's) over its
own picture (`m_BackgroundImagePath`: Corvo in Daud's dream) and count The Brigmore Witches'
corrupted charms (`ePlayerStat_CrackedCharmFound`) on the FOUND panel. The loading screen names
the map as `[MapNames]` does ("Rothwild Slaughterhouse", "Drapers Ward"). A pack movie's own
versions of a symbol stand in for it (`sh_listPanelWithTabs_DLC06`, `p_pauseMenu_DLC07`). The
pictures laid out by hand from the game's movie (the health and mana shards, the target card's,
the skip and chokehold gauges', the keyhole's, the pause menu's) are found again in a pack's
movie by walking the two movies' display lists side by side (`flash::bitmap_map_all`): the
packs' movies renumber their characters (`UI_HUD_DLC07`'s shards two below the game's), and
taken by the game's numbers they were other pictures or none. Whose map it is (and so which
movies) is now known as the map starts loading, not once it is in: before, the HUD built as a
level came in took the last map's, so Daud's first map drew Corvo's movie's art, and after his
trip from his base to Coldridge his shards were the Brigmore movie's other pictures, washed out.
A pack's pause screen is laid out the pack's way (`p_pauseMenu_DLC06` / `_DLC07`: Daud's
portrait on the right, `p_pauseMenu_DLC06_item`s with mirrored brushes and right-aligned labels
ending at `_menu_mc`, sliding left when chosen (our reading of the mirrored items), clipped to the
mirrored mask's span, the game over's reason right-aligned, Daud's portrait sliced); before, it
took Corvo's list and spacing, and the list ran under the title and over Daud's face. The
journal knows Daud's chapters (`DLC06_ChapterInfoList`, `DLC07_ChapterInfoList`, from the
stories' whole-game packages: "A Stay of Execution for Lizzy" with Lizzy Stride's portrait,
`UI_portraits_objectives_DLC07`); before, his chapter pane was empty. A tutorial page's title
fields no longer show their stand-in "WW" behind the title.
  Acrobat's `MantleAnimRate` speeds up the climb and its head animation together.
  Strong Arms shortens the choke hold and its progress indicator (the hold is `ChokeTime`,
  1.5 s, and the victim's In clip, 0.667 s: 2.2 s, as roshan's r614/blink research decoded the
  choke's states; let go once its loop begins and the victim breaks free: Corvo held through
  his Lose chain, 2.23 s, open to its blows from 0.674 s (`DisNotify_VulnerablePlayer`), the
  victim free after its own, `Generic_Choke_Lose_Slave` (now played), 1.5 s, so it can strike
  him before he recovers; before, it stood dazed for his 2.23 s, playing no clip of its own,
  and losing a choke cost nothing; won, the Win chain plays out, 2.47 s. His sword is put away as the
  choke takes hold and back in his hand as it lets go, where his clips say,
  `DishonoredNotify_ShowEquippedInvItem` (now cooked: hidden 0.02 s into `Sword_Choke_In_Master`,
  shown 2.02 s into the Win and Lose chains, 1.17 s into the Cancel), and drawing it, it shows
  as his hand takes it, 0.24 s into `Sword_Ready_Equip`; before, the blade stayed in his hand
  through the hold, between his arms and the victim's neck). When the scripts empty his hands
  (`DishonoredItemEmpty`: the Hound Pits, before a talk) he puts the sword away
  (`Sword_Ready_UnEquip`, `Sword_Sneak_UnEquip` crouched) before his empty hands take over;
  before, it was gone at once. While he chokes, his look is kept
  about the way he took hold (his sword tweak's `DisTweaks_Choke`:
  `m_fChokePlayerControlledYawDegrees_Left` 30 and `_Right` 20 degrees,
  `m_fChokePlayerControlledPitchDegrees_Top` 20 up and `_Bottom` 5 down, eased into), the victim
  held that way; before, he could turn anywhere and swing the victim round with him; Whirlwind speeds up
  sword hits and their arm animation; Fleet Fighter removes the drawn-weapon movement
  penalty. Healthy Appetite, Twist of Fortune (including automatic remedies), Unnerving
  Target, Plague Resistant and Plague Affinity now feed their gameplay effects. Remaining
  charm effects and original-game timing comparisons are still under audit.
  Blood Thirst uses the original adrenaline cooldown and burn rate. Its gains are the decoded
  ones (as roshan's r614/blink research found them): a sword blow its damage twice over, an
  assassination its victim's health 1.25 times over and a drop assassination's 1.5 times
  (`m_fAdrenalineMultOnHit`), and a won parry 20 (`m_fAdrenalineAddedParryWin`); before, every
  assassination gave a flat 60 and a parry nothing. Sustained Rage
  extends the cooldown, Vengeance gains adrenaline from health actually lost (even if
  healed that frame), and Carrion Killer gains it for player rat kills. Enemy blasts
  and music boxes do not earn Corvo rat-kill adrenaline. Full, the adrenaline shows as the
  original shows it, with no gauge (the HUD movie has none): the post-process graph's
  adrenaline vectors (`m_AdrenalinePp`) fade in over Corvo's `m_fAdrenalineFadeInDuration`
  (5 s) and out over `..FadeOutDuration` (6 s), with his stinger and the fatality's icon and
  keys among the special moves. Cooldowns and pending gains
  survive saves. Rat Scent (`Attribute_RatsAttackRadiusReduction`, 1) divides how near rats come
  before they bite Corvo, by one plus it (2 m standing, 0.6 m sneaking, halved); Scavenger
  (`Attribute_StatPickupCapacityBonusChance`, 0.5) gives each kind of ammunition of more than one
  round one more on its chance as he takes it. Both are as roshan's r614/blink research found
  them (the divisor is our reading of "divides the query's radius"). Script: `equipcharm NAME` equips a specific cooked charm for checks.
  Full elixir inventories disable the shop's purchase action without spending coins.
  Bolt movement, gravity and lifetime now stop during full Bend Time and advance at
  the world's slowed rate during partial Bend Time. In its last
  `m_fProjectileEarlyWakeupTime` (0.25 s, real time) every projectile, whoever's (bolts, grenades,
  tallboy arrows, thrown things), wakes to Corvo's own pace as the world comes back (0x00BF36F0,
  decoded for this rewrite).
  Ordinary bolts can be recovered from surfaces, bodies, and the air. Reinforced Bolts
  reduces the original 70% body-impact break chance to 20%; intact embedded bolts
  follow the struck character's skeleton. Recovering a bolt respects the quiver's
  capacity upgrades, and saves preserve both flying and embedded projectiles.
- **AI**: factions from the original data (guards, thugs, assassins, weepers, wolfhounds,
  tallboys on stilts with bows), sight, hearing, searching, ranged weapons, alarm bells
  that call reinforcements; feuding factions fight each other; weepers lunge and seize
  Corvo's arm (`DisTweaks_WeeperGrab`: break free with five attacks, or step out of reach).
  Characters walk and run with their stance's loops blended as the original's locomotion node
  blends them (`ArkAnimNodeLocomotion`, as roshan's r614/blink research decoded it):
  - Their velocity is taken in their own frame and smoothed toward the body's, at up to 20 m/s
    a second, less for a small difference (0x0090BC00).
  - The way they go picks the two loops either side of it (`WalkS_Revert`, `WalkW_Revert`,
    `WalkN`, `WalkE` a quarter apart). S and W play backwards; a weight from 0.98 takes all.
  - Their speed, stretched on a diagonal to the chord between the two loops, picks the two
    speed modes whose blended authored speeds bracket it (idle, walk, run).
  - Every loop plays at one phase, at the rate that keeps the feet on the ground: the sync
    group's, the master's length times the speed over the loops' strides summed by weight. A
    slow walk blends the walk with the idle at the walk's own cadence, rather than the walk
    played slowly with its feet sliding.
  - The stance picks the loops, as a body stance picks its locomotion modifier (0x00B71000). A
    guard on its rounds walks sheathed: `Empty_Walk_Patrol`, at `EmptyPatrol`'s 0.92 of its
    pace (116 uu/s, as the original was measured). Sheathed otherwise it walks `Empty_Walk*`.
    With its sword drawn but not fighting it keeps its patrol stance (`Sword_Patrol_Walk*`).
    Fighting it has `Sword_Walk*` and `Sword_Run*`, and panicking, its panic run. Before, a
    sheathed guard walked and idled in the sword-in-hand patrol stance with nothing in its hand.
  - Standing, a turn of more than 40 degrees plays its stance's turn clip for the nearest of
    45, 90, 135 or 180 degrees to its side (`Empty_Turn*`, `Sword_Patrol_Turn*`, `Sword_Turn*`).
    The body is shown turning across the clip, while its facing for the game turns at once; a
    smaller turn glides round.
  - Standing with its way more than 15 degrees off its facing, a character that isn't fighting
    or fleeing turns where it stands first, with its turn clip, then sets off. This is the
    locomotion component's static turn: below `m_fMaxSpeedForStaticTurn` 40 uu/s, over 15
    degrees, its path's speed 0 meanwhile. Before, it set off sideways while still turning.
  - Each gait goes at its loop's authored speed, as the locomotion component asks for its speed
    mode's, times its modifier's `m_fSpeedMultiplier`: a guard fights at its sword run's 7.7 m/s,
    faster than Corvo's 6 m/s sprint, and a wolfhound at 9.9 m/s. A panicking civilian flees at its
    panic run's 5 m/s. Runs used to be capped at 6 m/s.
  - Walking or running, it turns at its speed mode's `m_fRotationMaxSpeed`, from its pawn
    tweak's `m_pComponentLocomotionConfig` (the default's when unset). The turn speeds up at
    `m_fRotationAccelMultiplier` (2) times that a second, and slows in time to arrive (the
    locomotion's turn 0x00941330 and its integrator 0x004B2A30, decoded for this rewrite).
    Guards and townsfolk walk round at 90 degrees a second, and run round at 550-600. On a turn
    over `m_fMinAngleToTestWalls` (45) along its path, it turns 3 times as fast with a wall
    1.5 m ahead (`m_fTestWallsFrontDist`), 5.5 times with one only 1.2 m to the side it turns.
    Before, everyone turned at 344 degrees a second. A fighter facing Corvo close turns at its
    melee engagement's face-to rate (`DisTweaks_AISubState_MeleeEngage`'s `m_fRotationSpeed`,
    600 degrees a second) the same way; standing turns are as before.
  - In a blow, a surprise, a recovery or a taunt it turns only while its clip lets it
    (`DisNotify_NPCTurnControl`, now cooked: the pawn's `m_bAnimAllowsTurnControl`). A city
    guard's `Sword_Attack_MediumSmallB` follows Corvo through its windup (0 to 0.62 s) and holds
    its way as the blade comes (0.64 s on); its quick `FastA` and `FastB` track him as they
    strike; a blow with no window (`Sword_Attack_ShortBigA`-`E`) keeps the way it began. Before,
    a fighter swung round after him at 600 degrees a second through every blow, so stepping
    aside never made one miss.
  - Its speed eases at its locomotion modifier's `m_fAcceleration` and `m_fDeceleration` (a city
    guard's sword drawn 4.75 m/s² up, on its rounds 3.2; searching empty-handed 0.35, so it
    creeps off slowly), and slows in time to stop where its path ends; its way follows its path
    at once (the locomotion 0x0094A630). Blows, hits, holds, lunges and grabs still go and stop
    at once. Before, every character took its speed in about an eighth of a second.
  - `DH_LOCO_LOG` logs each blend's loops, weights and rate, with the facing and the way it goes.
  A relaxed walker (patrolling, or going back to its post) starts, stops and turns into its walk
  with its clips (its idle speed mode's start, stop and turn props in the
  `ArkComponentLocomotionConfig`s, by the locomotion component's rules as roshan's r614/blink
  research decoded them). From where it stands, with its path straight ahead past the props'
  straight distance (70 uu), it starts with its stance's `Empty_Walk_Start` / `Sword_Patrol_Walk_Start`
  within 15 degrees of its way, or else turns into the walk by the nearest 45, 90, 135 or 180
  degrees (`_TurnToWalkLeft90`...). Walking to where it will stand, its way ahead within 22.5
  degrees, it stops as a foot lands: `_Walk_StopLeft` half through its walk's loop,
  `_StopRight` at its start (the stops' `m_fMoveAnimIn`). It waits for the foot that brings it
  nearest the mark the straight distance short of its goal, and once stopped it is there (within
  `m_fUnaccuracyRadius`, 120 uu). The clip carries it meanwhile: still, then up to its walk's
  pace, or down from it to a stop, as far as the clip's root goes.
  On the move and facing its way, a character whose way turns back on itself by 135 degrees or
  more turns round with its walk's or run's 180 degree turn props by side
  (`Sword_Patrol_Walk_TurnLeft180`, `Empty_Walk_TurnRight180`, `Sword_Run_TurnLeft180`,
  `Empty_Run_TurnRight180`: two props spanning 45 degrees each side of 180, as the decoded moving
  turn has it). It slows to a halt as the turn begins and is shown turning round across it, then
  sets off the new way.
  A patrolling or guarding character plays an ambient idle of its stance, `AmbientIdle`'s group
  for its hand: sheathed, `Empty_Idle_01` to `_08` (a tall thug's `Empty_Idle02`, `05`, `07`);
  sword drawn, `Sword_Patrol_Idle_01` to `_04`. It plays every 30-60 s on its upper body, walking
  as well as standing (the patrol and guard behaviours' `DisTweaks_AISubProcess_AmbientAnims`,
  `m_bCheckForMovement` false), its legs keeping their stride (the upper body from
  `spine_0_jnt`, `NPC_Human_at`'s `UpperBodyFilter`); a blow, a fall or anything setting it on
  edge takes the upper body back and starts the wait over. Relaxed characters (civilians idling
  or wandering) have none. A guard turning on Corvo on the move draws its sword on the upper body
  too, its legs keeping their stride, rather than the draw being cut short. Calming down, it
  puts the sword away with its clip (`Sword_Patrol_UnEquip`), the blade going into the holster
  at its unequip cue, not at once. Both ways the blade now moves where its clip says
  (`DishonoredNotify_AttachEquippedItem`, now cooked: into the hand 0.4 s into `Sword_Equip`
  and `Sword_Patrol_Equip`, into the holster 0.87 s into `Sword_Patrol_UnEquip`, 1.2 s into
  `Sword_UnEquip`). Before, a drawn sword was in the hand the moment the draw began, the hand
  reaching for an empty holster; a character going straight to a blow still has it at once. A character that has just noticed Corvo (its attention at
  the head-tracking level: the original posts its look-at there and clears it at any other, as
  roshan's research decoded it; turning to face him the whole body turns; standing or on its
  rounds it says so as its head first turns, `DisAISubProcessHeadTrackBark`, our reading of its
  bark, `ATTENTION_HEADTRACK`: "Huh?"; on its walk, with
  what it heeds within 45 degrees of its back, it stops and turns a quarter its way, walking on
  once that is within 90 degrees of where it was heading, `DisAISubProcessHeadTrackPause`'s
  `m_fRearHalfAngleWidthToPause_Deg` and `m_fFrontHalfAngleWidthToResume_Deg`, as roshan's
  research decoded the pause) or speaks with him
  close by (or, not his enemy, now and then catches sight of him within 5 m before it: every
  8-15 s for 1.5-3 s, `DisAISubProcessFleetingGaze`'s `m_GazeInterval` and `m_GazeDuration`, its
  `m_fGazeRadius` 500 uu and `m_fGazeAngleDegrees` 80 either side, our reading; the suspicious and the friendly have their own, further on) turns to him with the original's look-at grids (`DisLookatConfig.DefaultLookatConfig`,
  an `ArkComponentLookatConfig`, as roshan's r614/blink research read it). Each of its modes, by
  stance (empty-handed, sword drawn, a search's patrol stance: the stance of the clip it plays) and
  gait (idle, walk, run), gives the torso's and the head's reach right, left, up and down (an
  idle empty-handed one: the torso 60 degrees each way, 35 up and 45 down; the head 65, 60 up and
  35 down) and two 3x3 grids of additive poses (`ADD_Empty_AimTorsoIdle_UpLeft` ...
  `ADD_Sword_AimHeadRun_DownRight`). The look, 90% of it across and all of it up and down
  (`m_HeadAndTorso_HorizontalPercentage`, `..Vertical..`), over the torso's and head's reaches
  together weights each grid's poses, so the torso and head each turn their share, eased in and
  out over a quarter of a second (that both span the whole look, `Start_Torso` 0 and `End_Head`
  1, is our reading). A rig without its mode's grids turns its neck and upper back instead. A
  scene's own look-at takes precedence. Nothing holding its eye, a character within 30 m looks
  about by the config's patterns (`m_ProcPatterns`): patrolling, its head alone
  (`m_fMaxTorsoInfluence` 0) looking ahead 10 s, glancing within 32 degrees either way, 20 down
  and 5 up, for 5-6 s, or making small movements of 8; searching, head and torso look left and
  then right about 90 degrees, 2.5-4 s each. Each sequence is drawn by its `m_fProbability`, its
  rules in turn (their `m_DurationRange`, repeats and corners), the look going to each target at
  its `m_SpeedRange` (our reading: the share of the way a 30th of a second); the sequences' small
  movements within them (`m_ParentSeqIdx`) are left out. The clips themselves switch the look off
  where they move the head their own way (`DisNotify_NPCDisableLookAt`, in whatever layer plays
  them: the body's, the upper body's or a gesture's): from the eyes or the head (its
  `m_LookAtFilter`), the whole look, as in an idle fidget, a gesture, a hit, a victim's clip or
  an attack; from the torso, the torso's share alone, as in a draw, a parry or a taunt (our
  reading of the filter, by the clips that carry it). Characters blink: their sets' `Blink` on the eyelid bones
  alone, every 0.5-6 s at 1-2 times its pace (`ArkComponentLookatConfig`), over whatever they
  play; a line's own face animation takes the eyelids while it lasts. Their faces play the
  face clip of what their body does, held to its time (the `DisAnimation` steps'
  `m_FaceAnimName`, found by the names they follow: the clip's own `_Face`, its variants'
  `Sword_Attack_ShortSmall_Face`, a big blow's `Sword_Attack_Big_Face`, a hit's
  `Empty_SmallHit_Face`, a surprise's `_Surprised_Face`), fading between them under the blink.
  An upper-body action's face shows over the legs' clip, and a weak flinch's over both.
  Weepers carry the plague (`plague.rs`, their pawns' `m_bHasPlague` tweaks cooked as
  `NpcPlague`). They have no blow: they follow, grab, weep standing (`Empty_Weep_Idle`) and
  cough. After any weeper's grab, none grabs for 20 s (`DisGlobalCombatManager`'s
  `m_fInhibitionTimeWeeperArmGrab`). Their weep behaviour (`TweakBehaviors_Weep_Default`, as
  roshan's r614/blink research decoded it) has them follow at a walk, only
  `m_iSimultaneousRunnerAllowed` (3) of them running at once. After its grab, a weeper stands
  weeping `m_fStandStillWeeping` (2-5 s) and stays until Corvo is 220 uu off. With him beyond
  `m_fHomeRadius` (15 m) of its home for `m_fLostTimer` (1-3 s), it gives him up and goes home.
  The cough comes every `m_fCoughingCooldown` (2-5 s) while Corvo is near enough to catch it,
  the weeper standing for the clip `Empty_Idle_Cough`. Its notifies spew the vomit
  (`weeper_vomit` at the `Puke_Spit` socket) and start the cloud (`DishonoredNotify_StartPlague`;
  the grab's retching loop starts one too). The cloud deals `m_iPlagueDmgPerTick` 4 every 0.5 s
  for 2-3 s to everyone within 3.5 m before the weeper with a clear line, other carriers
  spared, as roshan's r614/blink research decoded it. Anyone else it reaches gets out of it (`DisBehaviorEscapePlague`'s `GetOuttaHere`): at a
  run, straight away from the weeper's mouth to a metre past the cloud's reach, for 2 s after it
  last caught them (our reading), outranking a fight. One the cloud kills dies of the plague, its own
  death (`DisNPCAnim_DeathPlague`: `Generic_Death_Plague`, going limp where it says); before, it fell
  as from a blow. Corvo struck sees `ps_camera_weeperspit`
  and hears `Imp_Insect_on_Body`; his plague charms lessen the damage and turn it to mana.
  Flies (`WeeperFlies` at `spine_3_jnt`) hang about a weeper, buzzing within 18 m, until a second
  after it dies. The characters' clips start their own effects too (`AnimNotify_PlayParticleEffect`,
  cooked into `clip_marks`). `DH_PLAGUE_LOG` logs the coughs and what they strike.
  Spawners put their characters in other factions where the original does
  (`m_pFactionTweakOverride`: the Tower's guards serve Corvo, Lady Boyle's guests and guards
  are neutral, the Golden Cat and the Lighthouse have their own); armed characters Corvo
  hurts turn on him.
- **Combat by the original numbers**, in its units (Corvo has 70 health): each character's
  health, regeneration, accuracy and parrying are its pawn's attribute tweak
  (`m_pAttributeTweaks[1]`, the only slot authored, its `DisAttribute`s by difficulty: a
  prison guard 20, a city watch guard or overseer 40, an elite 50), its weapons those of
  its `m_ContentInventoryLoadout` (a sword's `m_MeleeDamage` 10/15/20/30 by difficulty, an
  elite's pistol `m_RangedDamage` 15/20/25/35, a tallboy's bow, an assassin's wrist bow).
  Corvo's sword deals `Twk_Inv_SwordCorvo`'s 10; guards parry with `m_ParryChanceOfStarting`,
  then `..OfChaining` up to `m_ParryChainsAllowed` in a row, a parry breaking their guard at
  `m_BlockBreakRate_Min`..`Max`; a character off balance from Corvo's parry dies to the
  counter (a fatality). A character's blow keeps its clip's timing: the clip plays as
  authored. The blow lands in the last `m_fDamageZoneMaxTime` (0.12 s) of its attack zone
  (`DishonoredNotify_AttackZone`), where the original's zone handler opens the damage, as roshan's
  r614/blink research decoded it. The attack ends once it may be broken off
  (`DishonoredNotify_AttackInterruptable`). Corvo's own blow lands 0.29 s into his swing: his A
  swings' zones end at 0.35 s, less his 0.05 s. Moves without a zone keep their fitted timings. A character going down lets its sword fall at its clip's `DisNotify_DropItem` (the
  deaths', the assassinations', the finishers'), else soon after falling. The sword becomes a
  loose body that lands beside it. A character struck flinches, and falls dead, by the side the
  blow came from: its front, left, right or back clips (`Sword_HitLeft_A`, `Empty_HitBack_A`,
  `Generic_DeathRightA`...), where it has them; hurt by no blow it knows of, it picks among them.
  Its quick deaths go by eighths of the circle as `DisNPCAnimDefinitions` lists them (front,
  front left, front right, left, right, and the back's three: `Generic_DeathFast_Front`,
  `_FrontLeft`, `_FrontRight`, `_Left`, `_Right`, `_Back`); before, every quick death was the
  front's, whichever side the blow came from.
  A character struck dead in a fight always falls quickly where it has the clips (every pawn's
  `DisTweaks_NPCPawn_Combat.m_fChanceOfFastDeath` is 1, `Twk_Pawn_DefaultNPC`'s and the levels');
  before, one time in two it played a slow, stumbling death (`Generic_DeathFrontA`...).
  Corvo's blade, leaving it standing, gets its weak reaction instead: the additive flinch by the
  side struck (`HitReactSmall_Additive`: `ADD_Generic_SmallHit_Front`, `_Left`, `_Right`,
  `_Back`) laid over what it does, its blow or step not stopped and no stagger. The blade's damage
  type names no reaction and every combat tweak leaves `m_bDisableWeakHitReaction` off, so the
  original's chooser makes it weak, as roshan's r614/blink research decoded it. Sets without those
  clips flinch as before. A bullet or bolt to a leg (below the hips) has it clutch that leg
  (`Sword_HitLeg_Left`, `Empty_HitLeg_Right`). A thing thrown at it (a bottle, a brick) gets its small hit, by the side
  it struck (`Generic_SmallHit_Front`..., with their stone-on-body cue). Shot with a bolt from
  ahead, those whose set has them take it with `Generic_ProjectileHit_Front`, `_FrontLeft` or
  `_FrontRight` (the elite guards). A bullet, or a grenade's blast, that leaves it standing
  knocks it down (the damage types' Knockdown reaction, as roshan's r614/blink research read it
  and saw in the original's capture). It flies back at least 4 m/s with `Generic_PushToRagdoll_*`
  by the side it came from, goes limp at the clip's cue, and gets up as from Wind Blast. A blow
  that turns it on Corvo shows its flinch; the sword comes to hand without its draw. His pistol's bullet (`Twk_Proj_BulletUpgraded`) deals 20, ×1.5
  within 9 m, and kills with a head shot (`m_bKillOnHeadshot`); a crossbow bolt deals the
  crossbow's 20, doubled on someone unaware (`m_fDamageMultiplier_Stealth`). Characters'
  shots hit at their `m_MaxAccuracy` close, falling to `m_MinAccuracy` at the end of their
  reach. A guard's pistol fires Corvo's own bullet (`Twk_Proj_Bullet`), drawing its tracer
  (`Ps_Pistol_StdTracer_01`), and a miss flies on past him, half a metre or more to one side,
  striking the world with the contact system's effect and its hole. The
  hurt regenerate `m_HealthRegenAmount` every `m_HealthRegenRate` s up to
  `m_HealthRegenLimit` once `m_HealthRegenInitialDelay` has passed. Overseers throw grenades
  as their grenade weapon's contexts do: lobbed at Corvo 10-40 m off
  (`DisTweaks_NPCLobGrenadeAtUnreachable`, 25 m/s, every 7-12 s, 3-5 s while he's out of
  reach), tossed leaping back from him 2.5-8 m off (`DisTweaks_NPC_OverseerJumpAway`), each
  grenade with its own fuse and blast (`Twk_Proj_Grenade_Overseer_*`: 3.5 m to characters,
  6 m to Corvo); the HUD movie's `grenadeIndicator` warns of each live grenade in reach,
  its arc turned toward it and its glow pulsing faster as the fuse burns. The unconscious
  are named `(Unconscious)` under the crosshair, and snore where they lie, carried or not, till
  they come to, die or are gone (their pawn's `m_pStartSnoringEvent` / `m_pStopSnoringEvent`,
  now cooked: `Guard_Snoring`, a loop of snores); before, they were silent. Enemies in an ambient scene (a matinee's
  loop: an overseer questioning a guard) break off it to fight Corvo. Swordsmen fight with
  their blade's moves (`DisTweaks_NPCAttackShort` within 2.35 m, `..Medium` lunging from
  2.35-3.75 m, `..Long` from 3.75-5.7 m, each within its angle and on its own cooldown, big
  blows at `m_fRandomBigHitChance`, with the matching `Sword_Attack_*` clips; with Corvo too
  close, or the short blow cooling down, `..StepBack` within 1.7 m, `Sword_Attack_StepBackA`
  carrying it back as its clip goes). Which moves and how soon again is their combat
  behaviour's attack pattern, one drawn from its `m_AttackPatterns` (a city guard's
  `TwkAttackPattern_SwordBerserker`: the short blow every 1.5-3 s, the step back 1-2 s, the
  lunge 2-4 s; an officer's `..BerserkerElite`: the long lunge and the charge every 15-20 s),
  its `m_ItemContextOverrides` turning moves off or setting their cooldowns (a 0-0 one leaving
  the move's own, our reading); and once one of them uses a move on Corvo no other uses it for
  a while (`DisGlobalCombatManager.m_fInhibitionTime*`: the short blow 2 s, the step back and
  the lunge 1 s, the long lunge 0.8 s, the charge 3 s, a step aside 6 s, back 8 s, as roshan's
  r614/blink research found them used). Those waiting outside the ring of those at Corvo
  (`DefaultAI.ini` `m_InnerSkirmishCaps`) keep their outer pattern's place about him, each to a
  side: the ideal reach of the move it names (`m_pIdealRangeSource`: a sword's flanker and
  strategist the long lunge's, 5.25 m; `TwkAttackPattern_Ranged` its firearm's or throw's) off
  to its flank (`m_fFlankAngleDegrees`: 15-60 degrees), rather than queueing at him (our
  reading of how they skirmish). They answer
  Corvo's block with a kick (`DisTweaks_NPCBash`: it breaks the block and shoves him back);
  a guard who parries plays its parry (`Sword_Ready_ParryWin_*`) and strikes back straight
  after (`DisTweaks_NPCRiposte`), one whose blow Corvo parries reels (`..ParryLost_*`), and
  one who isn't his enemy minds its personal space (`DisAISubProcessPersonalSpace`): crowded,
  it stops, turns to him and warns him off (`PATROL_PERSONAL_SPACE_WARNING`: "You there, move
  along!"), and with him still in its way as the warning runs out (`m_fWarnDuration`, 2.5 s)
  shoves him (`DisTweaks_NPCPush`, `Sword_PushBack_*`, with its "personal space" bark), warning
  again no sooner than 2.5 s and shoving 5 s (`m_fWarnCooldown`, `m_fPushCooldown`);
  they meet his blows and aim as their combat behaviour's `DisTweaks_AISubProcess_ManageAttacks`
  paces them (as roshan's r614/blink research decoded `DisAISubProcessManageAttacks`): a blow of
  his that threatens one (within `m_fAngleOfPerceivedMeleeThreat`, 30 degrees, of his facing) it
  may dodge, by its `m_DodgeLevel` (a tenth a level), leaning out of the blade's way
  (`Sword_DodgeLeftIn`, `_RightIn`) as it passes it by (`eDisMeleeResponse_Dodged`), then back
  (`_Out`) or, with him still in reach, striking out of the dodge (its riposte,
  `Sword_DodgeLeftAttack_Small`, `_Big`); after `m_IncomingAttacksBeforeBackStep` of his blows
  (an elite guard's 1, forgotten after `m_fTimeToForgiveIncomingAttacks`, 5 s) it steps back out of
  reach (`DisTweaks_NPCBackStep`, 3 m, `Sword_SideStep_Back`); his pistol or crossbow held on it
  (within `m_fAngleOfPerceivedRangedThreat`, 10 degrees) for `m_TimeForThreatToCauseSideStep`
  (2-3 s), it steps aside (`DisTweaks_NPCSideStep`, 2.5 m, `Sword_SideStep_Left`, `_Right`); each
  step within its reach and on its cooldown. Its flurries and the rest between them
  (`m_AttacksPerFlurry`, an elite guard's 2-3; `m_StaminaRecoveryDuration`, 4-5 s) and its
  aggression are its own behaviour's. Out of his view (behind its plane, as the original's
  offscreen test) a fighter strikes only after a warning (`COMBAT_THREAT_OFFSCREEN`: "Cut this
  bastard up for the hagfish!") and the wait after it (its combat barks'
  `m_TimeBetweenWarningAndOffscreenAttack`, 1-2 s for the guards and thugs); before, it struck from
  behind unheralded. A blow (a kick too) throws his arms from the side it came (`Sword_BigHit_Front`,
  `_Back`, `_Left`, `_Right`; empty-handed, `Empty_BigHit_*`, and a knockdown's `Empty_Knockdown*`:
  before, their set, `Ply_Empty_Hit_as`, was never cooked, so a blow left his empty hands still and a
  knockdown threw them as if they held the sword; with it and `Ply_Empty_FullBody_as` every set
  of his pawn's `m_AnimSets` is cooked);
  his view flinches away from the blow too (his combat tweak's `m_fMinHitReact_Camera` 400 to
  `m_fMaxHitReact_Camera` 700 by its damage from `m_HitReact_Min_Damage` 1 to `_High_Damage` 10,
  `m_fHitReactRandomness` 0.3 about it, read as rotator units: 2 to 4 degrees, our reading; before, the
  view held still);
  other harm, as from ahead. A big blow leaves Corvo reeling for `m_fVulnerableTime_BigHit_Dizzy`, and the world
  half greyed while he is vulnerable after it (`m_fVulnerableTime_BigHit` 2.5 s; 2 s after a knockdown,
  `_Knockdown`), as his combat tweak's `m_VulnerableTime_PpOverride` has it once its fallbacks
  (`Twk_Pawn_Corvo`, `Twk_Pawn_DefaultPlayer`) clear its other overrides: `m_PostDesaturation` 0.5,
  blending in and out at `m_fVulnerableTime_BlendSpeed` (2 a second); before, nothing showed it.
  The powers' and spells' gradings now set the depth of field too where they override it (the
  music box's tune clears the level's far blur); before, only the colours took them. Script
  `hurt D ANGLE big` starts the spell. His perfect
  parry is a block begun within `m_fTapForPerfectParryWindow` (0.2 s), or while his block
  clip's `DisNotify_BlockParryZone` lasts (`Sword_Ready_ParryIdle_In`, 0.001 to 0.431 s, now
  cooked), as roshan's r614/blink research decoded the block handler, within his sword's
  `m_fBlockAngle` (50 degrees). Before, a block raised 0.2 to 0.43 s before the blow was only
  a plain block. Up and down, his block takes blows within `m_fBlockAngle_Vertical_Up` (30
  degrees) above his view and `_Down` (50) below it (the blow's height its attacker's chest:
  our reading); before, he blocked looking at his feet or the sky. A plain block (not a parry)
  pushes him back (`DisTweaks_MeleeBlockPlayer`'s `m_fKnockbackImpulse_Min` / `_Max`, 5 to 8 m/s, as
  roshan's r614/blink research found the blocker's hit handler applies it; at random within it, our
  reading), a step of 0.2 to 0.4 m; before, he stood fast. When his blow and a guard's land together (their attack
  zones within `m_fVersusZoneMaxTime`, each facing the other) the blades lock
  (`StatePlayerMasterVersus`): "Mash [Left Mouse Button] !" (`DUI_Context_Versus`), the guard straining in
  `Sword_Versus_MinigameUU` and his arms in `Sword_Ready_Versus_MinigameUU`. His presses over
  1.6 s against his `MeleeVersusMiniGame_WinBig` (10) / `_WinMedium` (5) / `_LoseMedium` (2)
  settle it, one outcome to each pair of clips: at least `_WinBig` presses a big win, leaving it
  reeling (his `Sword_Ready_Versus_BigWin`, its `Sword_Versus_BigLose`, the next blow a fatality),
  `_WinMedium` a win that staggers it (`_MediumWin` / `_MediumLose`), `_LoseMedium` a loss, his
  blade forced aside (`Sword_Ready_Versus_MediumLose` / `Sword_Versus_MediumWin`), and fewer a big
  loss: thrown off balance (`Sword_Ready_Versus_BigLose`, then stunned: its
  `DishonoredNotify_Stunned` at 1.3 s and `StatePlayerMasterStunned`'s 0.1 s) as it presses on
  (`Sword_Versus_BigWin`). He can't strike or block until his clip unlocks him (its
  `DisNotify_AnimStateUnlock`: 1.46 s into the big win, 1.29 into the win, 1.88 into the loss;
  1.4 s for the big loss). A big win's broken guard lasts a second past his unlock for that
  fatality (our reading: its 2 s had run out inside his own 1.46 s clip, so no big win ever led to
  one). Before, a loss played a medium one, the big loss and the guards'
  big win went unplayed, a middling count was a stand-off of our own, and he could strike again at
  once. Script `lock N` locks blades with the nearest hostile swordsman, N presses in.
  Piero's Sword Crossing upgrade (`Twk_Upgrade_Sword`: `VersusMiniGameBonus` 3) counts as three
  presses to the good (our reading of "more effective when locking blades").
  Script `clash` sets one up with the nearest guard. Having lost sight of Corvo within 7 m,
  a swordsman may lie in wait for him where it stands (`DisTweaks_NPCAmbush`; thugs crouch
  in `Sword_Ambush_In`/`_Loop`), springing at him with a lunging blow (`_Out`) as he comes
  within the context's 2.5 m, or giving it up after 8 s (`_Cancel`). Script `ambush [NAME]`.
- **Bottle Street thugs' whiskey** (`whiskey.rs`, `npc.rs`): a thug carries its whiskey bottle
  on its hip (`Twk_Inv_WhiskeyBottleThug`: `Wpn_ThugBottle` on `HolsterBottle`), drawn into its
  left hand for two moves of its own among its blade's. Its fire breath
  (`DisTweaks_NPCWhiskeyFire`, within 4 m, every 1-2 s): a swig (`Sword_Bottle_Fire_In`), the
  flame spat through its lighter from its `Puke_Spit` socket (`Sword_Bottle_Fire_Loop` with its
  flame and `Snd_Civ_Thug_SpitFire`), striking at the clip's `DisNotify_WhiskeyFireDamage` along
  its line, 5 m long and 45 uu about it (`m_fDamage` 5, no blocking it), its smoke where it
  strikes (`SpittingFire_Hit`), and the end (`_Out`). Its bottle thrown
  (`DisTweaks_NPCThrowWhiskey`, from 6 to 20 m, every 10 s, 2-3 s with Corvo out of reach):
  `Sword_ThrowBottle`, let go at the clip's `DishonoredNotify_FireProjectile`, at
  `m_fThrowSpeed` 2500 uu/s, tumbling and trailing its flame (`ps_bottle_fly`); it bursts where
  it first strikes (`DisTweaks_WhiskeyBottle.m_pExplosionTweaks`: 30 within 2.5 m, Corvo within
  2 m, `ps_bottle_explosion`, `Imp_Glass_Bottle_Fire_Generic`). The fire setting people
  alight (`m_bPutToFire`, `m_ImmolationParams`) is left out. A thug's attack pattern
  (`TwkAttackPattern_FireBreather`) turns the throw off, its outer ones
  (`m_OuterSkirmishAttackPatterns`) don't: it throws only from outside the ring of those at
  Corvo, or with him out of reach (above or below it, not beside it), and breathes fire up
  close. Script `bottle`.
- **Things thrown at Corvo out of reach** (`thrown.rs`): guards and thugs throw with their bare
  hand (`Twk_Inv_ThrowingHand`'s `DisTweaks_NPCThrow`: from 7 to 30 m, every 6-10 s, 2.5-5 s
  with Corvo out of reach), `Sword_ThrowRock_Floor` / `_Pocket` let go at the clips'
  `DishonoredNotify_FireProjectile`, one of the throwables (`Twk_Thrown_CommonExterior`: a
  piece of metal, a brick, a broken bottle) at 2500 uu/s, tumbling; it harms Corvo by the
  hand's ranged damage (5/8/10/12 by difficulty) and sounds where it strikes as the contact
  system's `ThrownRock`, falling to rest. Their attack patterns turn it off as for the thugs'
  bottles (`..SwordBerserker`'s `NPCThrowObject`): from outside the ring or with him out of
  reach only. Script `rock`.
- **Stealth as the original measures it** (`stealth.rs`): each character sees with its pawn's
  `DisTweaks_Vision` (a focused cone, 45 degrees out to 35 m, and a peripheral one, 160 degrees
  out to 17 m, each looking far less up than down: rooftops hide; each an elliptical cone, its
  bounds between the across and the upright angles along an ellipse, 0x00BEC910) and pays attention with its
  brain's `DisTweaks_PawnAttention` (one for an unsuspecting enemy, one for a suspecting one, one
  for everybody else). Seeing Corvo raises attention by his visibility
  (`Twk_PlayerVisibility`: his light value normalised over the darkest and brightest of the
  scripts' `DisSeqAct_SetPlayerVisSettings`, the `DisStealthVolume` he stands in or the map's
  `m_pMapPlayerVisSettings`, plus his speed; swimming under water hides) plus what nearness
  adds (`m_DistanceValueTuning`), scaled by difficulty; out of sight it leaks away. The cones
  and the nearness take the point where the onlooker's eye level meets Corvo's cylinder (87.5 uu
  standing, 65 sneaking), and he's in sight when any of five points has a clear line from the
  eye: the corners and the middle of `Twk_DefaultVisRegion`'s strip (30-150 uu above his feet
  standing, 50-90 sneaking, 30-60 crouched by the world; 35 uu out toward the onlooker, 20 wide).
  So a railing or a crate hides a sneaking Corvo, but a head above it doesn't make him seen (as
  roshan's r614/blink research decoded the sight test, 0x00C669C0 and 0x00C77FC0). The cones look
  along the onlooker's head: its facing turned by its look-at's aim while it looks at something
  (Corvo it has noticed, its looks about), unless that is within `m_fVision_BoneNullzone_Deg`
  5 degrees of its facing (the vision component's eye update, 0x00C676A0). A guard glancing aside
  on its rounds sees aside. An enemy
  that has him in sight keeps him there without a clear line while he stays within its
  attention's `m_fDistanceToLoseSight` (3 m: round a corner, behind a crate). His light
  value is read as the original's visibility component reads his light environment, measured
  on the original by roshan's r614/blink research: `(L / 4 pi)^(1/2.2)`. L is the light volume's
  baked light where he stands (its ambient and directional luminance, which carries the static
  lights) plus each live light's brightness x luminance x falloff. Live lights are the sky
  (twice its brightness), the directional light where it reaches him, and the dominant, movable,
  toggleable or characters-only (`LightingChannels.Static` off) points and spots. On Boyle's
  street the baked share matches blink's measurement (0.269 at one point); the totals come out
  0.43 / 0.37 / 0.25 where the original reads 0.59 / 0.31 / 0.21. `DH_VIS_LOG` logs it. Its level
  follows the tweak's thresholds: the head turns to him, the body turns to face him, the
  character investigates, then he's busted. What it hears raises attention by the tweak's
  increases (an anomaly, danger). A character's gunshot is heard 60 m away (`DisTweaks_NPCFireGun`'s
  `EAINoiseLoudness4`), as Corvo's pistol is; a bow, like the crossbow, makes none firing.
  Outside a room shared with it, a noise is heard only along a clear line past the level's
  walls, as the noise's dispatch traces it outside the audio rooms (0x00C5A760 -> 0x00BB50D0,
  as roshan's r614/blink research found). Before, outdoors, footsteps and blows carried through
  walls and buildings. How each noise's context raises attention follows the hearing's switch
  (0x00B40B70, decoded from the original for this rewrite). A footfall counts as an anomaly,
  heard from the maker's
  height. A rat swarm and a watch tower's attack count as danger, and a Wolf-of-Light zap as a
  threat. An impending explosion, a flare's burning, an ally's notice or search request and
  ambient white noise raise none. Sneaking, the HUD effects movie's black shroud darkens the screen's edges
  (`BlackShroud`, tweened in 0.35 s) until someone busts him, with the entering-sneak sound.
  Crawling, brought lower than a sneak by the world (see Movement), his stance gives
  `m_fVisLevelBonus_Autocrouching` (-1) as the original's does, and sneaking's stillness too. A
  slide is its own stance and doesn't count as still (roshan's r614/blink research). `DH_ATTN_LOG=1` logs attention levels, `DH_VIS_LOG=1` the light range, the value
  and the stance.
- **The interface movies' animations as authored** (`flash.rs`): `dhtool cook-ui` also
  writes each Scaleform movie's timelines (`ui/<movie>/timeline.json`: every sprite's frames
  as the SWF has them — display-list places, moves, colour transforms and removals, frame
  labels, and the frame scripts' `stop`/`play`/`gotoAndPlay`/`_visible`), and the game plays
  them at the movie's frame rate with nested clips running on their own, driven from code the
  way the original's ActionScript drives them (`gotoAndPlay("fillIn")` on `right_mc.mc1`).
  Bitmaps are drawn with their Flash colour transforms (multiply, then add, in the movie's
  gamma space; `flash.wgsl`), clipped to their shapes (repeating fills tile) and cut by the
  masks over them (rectangular: cut on the CPU where square to them, else in the shader as
  drawn, turned or mirrored). Masks set from code (`setMask`, `FlashClip::set_mask`) cut
  bitmaps the same way, and text fields to the mask's rectangle. A field turned in its mask
  (the trials' welcome scroll) is laid out on a picture of its own by a camera of its own, then
  drawn as a bitmap is, turned with its clip and cut by the mask in the shader: Bevy mangles
  the letters of a turned text node it clips. The camera stops once it has drawn the picture,
  and lays it out again when the text changes.
- **Awareness markers** (`awareness.rs`, the HUD movie's `awarenessIndicator` and the HUD
  tweak's `m_AwarenessMarkerSettings`): two mirrored fans of three lightning bolts around the
  head of whoever notices Corvo, played from the movie's own timeline: a bolt lights for each
  attention level reached (head track, turn to face, investigate: a red flash settling
  white), goes dark again as the attention falls, and all three fly off red when he is
  busted; the fans fade in as the marker comes up, out once the attention has leaked away,
  at once when the character goes down. Markers shrink with distance (500 / (tan(fov / 2) x
  its distance in units), at 75%: `m_ScaleVariation`) and vanish within 2 m
  (`m_AlphaVariation`). One whose character is off the screen stands at the screen's edge, the
  symbol's off-screen frame turned towards it (mirrored on the left), sized 50-150%
  (`m_fMin/MaxScaleOutsideFOV`); a marker shows while its character is seen (on the screen or
  in a clear line from the eye) and a second after (`m_fFadeOutDelay_NowHidden`), as roshan's
  r614/blink research decoded the marker's tick. They show on enemies and on those the scripts name
  (`DisSeqAct_OverrideAwarenessDisplay`: Emily seeking at hide-and-seek), and reaching turn to
  face plays the detection stinger (`m_pAwarenessStingerEvent` `Music_Player_Detected` at
  `m_AttentionLevelToPlayAwarenessStinger`). The script's `aware 1,2,3,4,0` steps every
  marker through levels (tests).
- **The location banner** (`location.rs`, the HUD movie's `hud_location` and its `Location`
  class): `DisSeqAct_ShowLocationDiscovery` puts the place's name up as the original does — a
  big first and last letter around the rest (Emerge BF at 42 and 31, stretched 1.2 high),
  revealed from the middle by the growing mask while the separators slide in across each
  other, the feathered ornaments open at either end and the backing widens from 30%; after
  the HUD tweak's `m_fLocationDiscoveryDuration` (5 s) it fades as the separators draw back,
  with the `Discovery` music cue, but for the two that open the Tower and the Flooded District
  (`m_bNoSound`; before, the cue played over them too). Script: `location NAME`.
- **The front end and pause screen as their Scaleform movies draw them** (`frontend.rs`):
  the title (`m_StartScreen`: the logo, "PRESS ANY KEY"); the main menu over the menu map's
  flying camera (`m_MainMenu`: blades, compass, splatters, logo, Corvo's portrait, and the
  slanted button bar at the bottom right laid out as `MainMenuButtonBar` lays it out —
  `m_MainMenu_btn_`s sized to their labels, the one chosen inverted on its light brush and
  grown); the new game's difficulties (`m_nGame`: the `lib_titleMc` title, the brushed list,
  Corvo's portrait and the description for the one chosen, the help bar's `ACCEPT` and `BACK`:
  `SecondaryScreen`); the pause screen (`p_bkgd` and
  `p_pauseMenu`: Corvo's mask, the brush frame, "PAUSE" up the left, the list masked to its
  slanted panel; its backdrop drifts as `_common.AnimatedBackground` makes it: the grain at
  15%, the shards and blades flying in and swaying). Dying, Corvo falls with his death's clip
  on his own rig, his hands and the view going with his body. The clip is by the side the last
  blow came from, named for it as the characters' deaths are: from ahead he falls on his back
  (`Generic_Death_Impact`), from behind on his face (`_Back`), from the left or right
  (`_Left`, `_Right`). From a fall he gets `Generic_Death_FallImpact_Back`, killed in the water
  `Generic_Death_Water`, and drowned `Generic_Death_Water_OutOfBreath`. The view takes all of his camera bone's turn as he falls (our
  reading). Dead (once the death has faded,
  `m_fDeathFadeDelay`) or ended by the scripts, the same screen is the game over menu:
  "GAME OVER" up the left, the reason on its brush ("You have met your demise." or the
  scripts'), the mask sliced (`anim_slice`), and `Resume From Last Save`, `Load game`,
  `Back to Main Menu`, `Back to Windows`. The movies' vector shapes are drawn into images at cook time (`swfvec.rs`:
  solid and gradient fills, strokes) and the symbols they import from the shared library and
  the options and load screens are copied in (`ImportAssets`); the menu clips play in real
  time over the paused game. Script `flash MOVIE SYMBOL [X Y]` shows any symbol.
- **The main menu's flight and its movie's choreography** (`menuopen.rs`, `vignette.rs`,
  `dlcscreen.rs`), from the movie's own code (`UI_MainMenu`):
  - Its screens tell the menu map where they are as its `TransitionHandler` does (the map's
    `GFxEvent_FSCommand`s: `OpenStartScreen`, `ToMainMenuScreen`, `ToNewGameScreen`,
    `FromLoadScreen`...). The title is seen from its own camera over the drowned boat, and a key flies
    it over the river to the street; New Game, Missions, Load and Options each fly to a view of
    their own and back. Before, the title was seen from where the player stands, behind the reeds (its
    camera's order was given before the scripts were there to take it), and the menu cut
    straight to its street.
  - The torn dark edges over the main menu, the pause menu, the mission's statistics and the store
    (`_common.Vignette`): open from 110%, flickering between 95% and whole every tenth of a second, a
    white flash as the main menu changes screens. Before, only the journal and the story packs' menus
    had them, and still.
  - The title fades in, its logo behind it. The main menu's logo swings in from four times its size, its
    lines, brush and letters landing one after another; the compass's wheels close in, the splatters and
    blades fly in from outside, Corvo's portrait slides in, each button lands in turn; then all of it
    sways slowly, seen in perspective, the blades drifting. It leaves sinking, the portrait and
    splatters to the right. Before, everything faded in at once and was gone at once.
  - The button bar stops a tenth of the screen short of its right edge (`_offsetOriginX`) and goes round
    at its ends (`_bSelectionLoop`); Escape goes back to the title (`BackToStartScreen`).
  - Downloadable content has its button at the left, by the X key (`DLC_Button`), and its screen
    (`m_DLC_screen`). Before, it stood in the bar, and its page was a plain list.
  - A new game's difficulty chosen, the brightness is set first (`NewGameMenu.DisplayGammaSetting`), then
    the question asked, no going back to the brightness.
- **The Quick-access Wheel as `UI_PowerWheel` draws it** (`wheel.rs`): everything Corvo
  carries round the wheel as `WheelHandler` places it — the weapons in `weaponsOrder`
  centred at the top, the powers in `powersOrder` on from them, `360 / count` degrees each,
  their discs at 75% on the 500-wide circle's rim with their counts, the separators between
  the groups, the indicator turned to the one pointed at (dark on its light disc), its
  illustration (`item_schema`) and name in the middle.
- **The number keys' shortcuts and their dock** (`powers::Shortcuts`, `dock.rs`): ten slots, as
  the original's power wheel keeps them (roshan's r614/blink research). Those he hasn't set
  himself fill in turn from `m_AutoAssign_KeyboardItemOrder` by kind: weapons 1-5, the Heart 6,
  powers 7-0, refilled each time the wheel or the dock comes up. A number key with the wheel
  open puts what it points at on that slot, or takes it off (`UI_P_AssignShortcut` /
  `UI_P_UnassignShortcut`); alone it shows the dock and takes the slot as it's let go. The
  mouse wheel steps through the filled slots from the last taken and takes the one shown 0.33 s
  after the last step (`m_fShortcutsInputTimer`). The dock is the movie's `shPC_` with its ten
  `shPC_item`s (keys, discs, art, counts; an empty slot's broken ring), laid out and animated
  as its own ActionScript has it (`PC_ShortcutsHandler`, `MovieClipCreator`, disassembled from
  the movie): with the wheel it rises 40 under it, alone 10 with the slot shown at 110 %; a
  slot taken, the others fade, it glows and rises 20, and the dock fades and drops. The keys
  and counts are drawn as text (the clip's round key backing is a vector shape). `scroll N`
  turns the mouse wheel in test scripts. With the wheel come the elixir counters (`elixirs.rs`,
  the movie's `shPC_potions` and its `PC_PotionsCount`, as roshan's r614/blink research read
  it): at the bottom right of the HUD's safe area, the health elixirs above the mana ones, each
  with its count and the key that drinks it, slid in from 150 to the right (0.45 s, 0.55 s); an
  empty count dims its icon and key, and a drink plays its icon's stroke.
- **The pad's D-pad shortcuts** (`powers::Shortcuts::pad`, `dpad.rs`): four slots of their own,
  filled from `m_AutoAssign_GamepadItemOrder` (the pistol, Blink and the Heart first) by the
  power wheel tweak's kinds and priorities (`m_AutoAssign_ShortcutUp`..: the Heart up, a power
  down, weapons right then left). A direction held shows the movie's `shortcuts_mc`
  (`ShortcutsHandler`, disassembled from the movie) at the safe area's bottom left: the D-pad
  (`lib_quickPotionDPAD_Multi`) with the four discs round it, the direction's grown to 90 %,
  glowing, its arrow lit; let go, the D-pad and the others fade, the slot glows and slides to
  the middle, the whole fades, and what it holds is taken. With the wheel open (a pad in use)
  it shows instead of the dock, and a direction puts what the wheel points at on its slot (or
  takes it off). The elixir counters are then the pad's (`potions_mc`, `PotionsCount`): side by
  side, health right with B and mana left with X, the buttons that drink them in the wheel; the
  elixir tutorials say so (the console's `m_AcquiredElixirTutorialMessage`,
  `m_UseElixirTutorialMessage`, not the PC's `_PC` ones).
- **The quick elixir prompt** (`quickpotion.rs`, the power wheel movie's `quickPotion_mc` and
  its `QuickPotionMenu`): low on health with a health elixir to hand (not as another body, with
  the wheel shut and the HUD up), the HUD's tick opens it (decoded from the executable,
  0x00B9F6E0: the wheel's mode 4) where the shortcuts stand: the D-pad with the elixir on its
  right slot and that arrow red, or on PC the health elixir's key in a box
  (`QuickPotion_DPAD.SetIcon`). It fades in, the elixir comes out (Back.easeOut 0.25 s) and
  pulses (its circle to 75 % and 20 %, its glow to 20 %, every 0.75 s). The pad's D-pad right
  or the key drinks: the elixir's `consume` flash, its circle swelling as it fades, the whole
  fading 0.35 s on; healed, or out of elixirs, it fades. While it is up the interaction window
  waits (`m_bBlockInteractionWindow`). Its sound, `UI_H_quickPotion`, is an empty event in the
  original's bank, so it opens silently there too. (Imported library symbols now bring their
  text fields with them, which this key box needs.)
- **The crosshair** (`crosshair.rs`, the HUD movie's crosshair symbols): the original dot,
  and over something to use the HUD tweak's `m_InteractionCrosshairSettings` symbol by
  `eCrossHairStatus` (a hand to take, a note with an eye to read, a hand to carry, a padlock
  for a locked door that can be broken down (its tweak's `m_pBreakSteps` authored, 187 of the
  383 doors) and the barred padlock for one that can't, a door with an arrow for a way out to
  another map (whatever its use goes on to set or go to the player's travel destination,
  `CHS_OVER_DOOR_LEVEL_TRANSITION`, or raise a `ChangeLvl_*` remote event, which the campaign
  scripts answer with the map change: 103 exits on 37 maps; before, only the first, 47 on 14,
  and the Flooded District's, the Overseers', the bridge's, the Hound Pits', the Prison's and
  Brigmore's ways out showed the plain ring), a ring for anything else) keeping
  the dot where the tweak does; otherwise
  the left hand's reticle (pistol, crossbow, grenade, sticky grenade, spring razor, power) in
  its `EDisCrosshairState`: ready, empty (no ammunition, too little mana) or red over an enemy.
- **Keys named in the HUD's words in the PC converter's blue** (`keytext.rs`): the original's
  `ConvertButtonTags`, on PC, sets each bracketed key in `#B1C0D7` within the words around it
  (`[F] Open`, `Press [J] to read`): in the interaction window's actions, the special moves'
  words, the context line, the game messages, the tutorial line and window, and the tutorial
  notes; the rest of each text keeps its own colour, the keys fading with it. A pad in use,
  each action's key is its pad button under the scheme in force, drawn as the converter's image
  substitution draws it (the library's `X360_*` icon, at most 35 square, in the line: the
  words leave it a gap, the icon laid over the gap where the text's layout put it), with the
  pad's own words where the HUD tweak has them (`m_InteractionTexts_Gamepad`,
  `m_PressKeyToAdrenalineKill_Gamepad`); in the Flash fields too (the tutorial notes: each
  button its own span of the field, the icon laid over it where the field's layout put it,
  scaled with the field), but for a field turned in a mask, which names the button (`[RT]`).
  A text emptied has its layout redone (Bevy keeps a text's last lines while only its spans
  go: "Give the letter to the Empress" had stayed on the screen through the Tower's scenes
  after the scripts hid it, and any HUD line cleared to nothing stayed as it was). The keys are
  named as the original names them (`Settings.int` `[Keys]`: `[Space Bar]`,
  `[Left Control]`, `[Mouse Scroll Up]`; in the options' keyboard mapping too, `One` for
  the 1 key), bracketed in the tutorials and messages as in the interaction texts. The mouse's
  left, right and middle buttons are icons in the words, without brackets, as the pad's are (the
  library's `PC_MouseLeft`, `PC_MouseRight`, `PC_MouseMiddle` for `$LMouseButton$` and its
  siblings, read from the installed game; the other one where Windows has the buttons swapped,
  0x00B8C630). Before, they were spelled out, `[Left Mouse Button]`; they still are in the options
  and in a field turned in a mask.
- **The interaction window** (`intwindow.rs`, the HUD movie's `hud_intWindow`): right of the
  crosshair, the name of what Corvo looks at over a faint rule and what he can do with it,
  in the HUD tweak's `m_InteractionTexts` (`[F] Loot` to take, `Hold [F] Carry` a body; a
  prop's own interactable text, `[F] Carry`), on the window's brushed backing.
- **Taking a pickup**: its mesh flies to Corvo as he takes it, from where it lay to just under
  his eye, then is gone (every pickup tweak's `m_fTravelToUserTime` 0.1 s and
  `m_TravelCameraOffset` -50 units; that the offset is below the view is our reading). Before, it
  vanished where it lay. `DH_PICKUP_LOG=1` logs its flight.
- **Move and context prompts** (`prompts.rs`): the HUD movie's `InteractionsIcons` at the
  bottom right — for each special move within reach, its `hud_interactionIc` icon and keys
  (assassinate `[Left Mouse Button]` and choke `[Left Control] [Hold]` behind someone
  unaware, pickpocket `[F]`, a drop assassination falling onto someone, a Blood Thirst
  fatality `[Left Control] + [Left Mouse Button]`, a ledge to mantle `[Space Bar]`; the mouse's
  buttons drawn as icons), stacked in the order of `m_InteractionTexts`, choke under assassinate
  as in captures of the original (before, over it),
  from the bottom and faded in 0.35 s; and its `InteractionsMessage` at the left — what Corvo
  holds or is in the middle of (`[F] Drop` a body, `[F] Drop` / `[Left Mouse Button] Throw` a prop,
  `[F] Drop` / `[Space Bar] Jump off` a chain, `[F] Exit Keyhole`, `Mash [Left Mouse Button] !`
  in a weeper's grip, `[Left Alt] Exit Spyglass`, `[Right Mouse Button] End Bend Time`,
  `End Dark Vision`, `End Possess`, and with a Blink or Daud's summoning aimed
  `[F] Cancel Blink`, `[F] Cancel Summon`) sliding in under its rule. Use gives the aim up as
  the words say: Blink fizzles (`m_pFizzleSoundEvent`, Daud's `Snd_Pwr_Transversal_Cancel`;
  the component's cancel ends its targeting in state 3, 0x00BFAB80) and waits its cooldown. The words are the HUD
  tweak's `m_InteractionTexts` by `EDisUIInteraction`, cooked from `Twk_InGameUI.int`.
- **The tutorial window** (`tutwindow.rs`, the HUD movie's `TutorialWindow` at the bottom
  left): the first new rune, bone charm and mission clue bring up the HUD tweak's hint
  (`m_PressKeyToBuyPowers`, `..ToEquipBoneCharms`, `..ToReadChapterNoteMessage`) with its
  picture (`_img_mc`'s frame, the entry's `EDisTutorialType` less one: a gear for a tutorial
  note, a note, a bone charm, a rune), popping in from the left at 250%, its parts
  drifting to and fro while it stays its `m_fTutorialWindowDuration` (10 s), with the
  window's notification sound. Windows and tutorial lines share the HUD's tutorial stack
  (`m_TutorialStack`, as the exe keeps it): one entry is on screen at a time, the line or the
  window, the scripts' lines ahead of the rest; only the one shown has its time run, so none
  is lost under another, and a cycling line of the game's own at the head hands the screen
  round every `m_fTutorialCycleDelay` (5 s).
- **Grenade throwback**: armed projectiles can be picked up with Use, dropped with Use, or thrown with
  primary attack without resetting their fuse or spending inventory ammunition. Enemy
  grenades use difficulty-scaled damage and Clockwork Malfunction's additional fuse time;
  returned grenade kills have their own statistic, while untouched enemy grenade kills
  are not credited to Corvo. Sticky grenades and explosive bullets retain their damage types.
  Saves retain live grenades (including carried ones), remaining fuses, attachment and
  ownership, plus deployed springrazors and their arming/trigger timers. NPC references
  remap by saved spawner; sticky grenades remain attached to world surfaces.
  Loading also clears the opening matinee's stale fade override, avoiding a black
  screen while the restored world and explosive fuses are already running.
- **Cooking grenades**: the button held pulls the pin and the fuse burns in the hand — the
  HUD movie's `GrenadeCooking` gauge at the crosshair counts it in hundredths, pulsing every
  half second; let go, the grenade flies with what's left; `[F] Cancel Cooking` puts it back;
  held to the end, it goes off in the hand. Over someone asleep, the crosshair's info line
  (`crosshairInfosTxt_mc`) gives their type's `m_AsleepCrosshairText`.
- **The objectives popup** (`objnotify.rs`, the HUD movie's `hud_objW` and its
  `ObjectivesNotification` class): an objective added, updated, completed or failed puts up
  the original popup at the top right — the HUD tweak's title (`New Objective`, `Objective
  Updated`, `Objective Completed`, `Objective Failed`: dark capitals on the pale bar), the
  objective's name on the dark bar, the lozenge and its state's mark (`!`, a check, a red X
  with shards), then its tasks one at a time beneath (each fading in with a glow of its
  state's colour and its own mark, 3.5 s each), everything sliding and spinning in and out as
  the class tweens it, with the UI theme's objective sounds; popups queue, the first of a level
  waiting 2 s (`m_fPopupDelayOnGameStart`, the wait standing still while paused). Script:
  `objpopup added|updated|completed|failed NAME|TASK|TASK:completed`.
- **Breath under water** (`oxygen.rs`, the HUD movie's `hud_oMeter` and its `OxygenGauge`
  class): the crystal gauge swings in at the bottom right over its swirling backing, its fill
  masked to the breath left with the pointer at its top (tweened 0.45 s), a glow pulsing
  behind; it fades once he has his breath back. Script: `breath N`.
- **The level scripts read health and mana** (`SeqAct_GetProperty`): Corvo's `Health` and
  `m_Mana`, a character's `Health`, into the op's Int and Float variables. The Brigmore Witches'
  opening hurts Daud with its poison only while he has more than 30 health, the Drop Attack
  trial keeps his mana between rounds (at least 20), and the Draper sewers read their witch's
  before her teleport; before, the op read nothing, so the poison never hurt him and the trial's
  kept mana was always the 20.
- **Which subtitle shows** (`kismet.rs`), as roshan's r614/blink research read the
  conversation manager's tick: every line said (conversations, barks, cutscenes) is listed
  until its voice stops or its speaker falls, as a main subtitle or a secondary one
  (`m_bMainSubtitle`: the barks are authored secondary) with its voice radius
  (`m_fVoiceRadius`: 30 m by default, the barks mostly 45 m), both cooked per line; each list
  offers the line whose speaker is nearest for its radius (`1 - distance / radius`, none past
  it), and the HUD shows the main list's, else the secondary's (Main Dialogue: never). An
  audiograph's words come first, and so do those of whoever says the dominant line (the
  one the voices' ducking keeps loud, below: the dominant hook's weight of 99). A line
  without words still plays its voice (a grunt).
- **Subtitles, game messages and tutorials** (`hudtext.rs`): placed, sized and coloured as
  the HUD movie's fields are, scaled with its stage — the subtitles (the body font at 24,
  `#e8f7db`, centred in a box from 582 units down; no speaker's name, as the shipped HUD's
  `subtitles_mc` places only `_txt`, not the `_NPC_Name_txt` its `SetSubtitles` fills; opened
  and closed over 0.25 s, `Strong.easeOut`), the game messages above them (from 522
  down, `#e3f2d6`) and the level scripts' tutorial above those (`TutorialMessage`: one at a
  time, fading in 0.35 s as it settles from 110%, out in 0.15 s). Their fields' dark Flash
  drop shadows (the subtitles' blurred 8 at strength 1.9, the messages' 5 at 1.5, the
  tutorial's 5 at 1.2, a unit off) are drawn soft (`softshadow.rs`): faint copies of the text
  on two rings a third and two thirds of the blur out, beneath it, building up where the
  letters are close as the blurred alpha does, and fading with the text. The crosshair's
  information line has its own (8 at 1.2), and so do the Flash movies' text fields whose
  placements carry a drop shadow or glow filter (`PlaceObject3`'s filter list, cooked into the
  timelines: the HUD's pickup log, objective markers, interaction window, tutorial window and
  objectives list; the journal's and the shop's), at the field's scale on the screen. Script:
  `message TEXT`, `tutorial TEXT`.
- **Stance** (`playerstate.rs`, the HUD movie's `hud_icPlayerStates`, by
  `EDisUIPlayerState`): crouched, a figure crouching (or creeping, moving) plays in from
  standing at the bottom left over its swirl backing, and back up as he stands.
- **Taking damage as the original shows it** (`hudfx.rs`, the HUD effects movie
  `UI_HUDFX.HUDFX` and its `DirectionalDamages` class, disassembled), each blow's d being its
  damage as a share of `m_fMaxDamage` (70) x 100: the screen's edges
  redden (the movie's edge strip on all four sides, the sides at a third, alpha raised by
  `0.01·d² + 0.4·d − 1` per hit, held `max(40·d ms, 2.5 s)`, faded over 3.5 s); the hit
  sprite (`dirHitSprite`, played from its timeline) lands on the screen's edge towards the
  blow, in from further out and larger: the lighter splatter under 20 damage, the heavier
  above with the cracked glass coming up over it, the glass shaking and blood flying off
  (more, and the glass glinting red, above 50, 70 and 90); held `max(35·d ms, 1.5 s)`, faded
  over 1.2 s; the arc (`_indic_mc`) points the way, flashing in and fading. Low on health,
  Corvo's `m_HealthEffects` put up their looping camera lens effects (`ps_Cam_NearDeath_01`
  under a third of his health, `_02` under a sixth: a red glow at the screen's edges) with
  the sounds
  his `m_BarkCues` give them (`Snd_P_Near_Death_Lvl_1/2`, the stinger, the regeneration as he
  recovers); his eyes coming out of water, `m_pWaterExitEffectTweaks` (`ps_camera_water`) runs
  down the lens. `DH_NO_HUDFX=1` puts back a plain red flash.
- **The HUD's layout** (`hud.rs`'s `MovieSpace`, as roshan's r614/blink research decoded the
  HUD's movie space and layout, 0x00BA5840 and 0x00B96250): the movie's 1280x720 stage fitted
  whole and centred, and its corner clips set on the PC's safe area, `m_fSafeAreaRatio_PC` 0.9
  of all that is seen (the movie places them on the console's 0.85 of the stage): the gauges
  and the context line with `masterHUD_mc` at its top left (64, 36 on a 16:9 screen), the
  objectives and the target card with `objectives_mc` at its top right, the pickup log 54 in
  from that (`m_PickupLogOffset` below the objectives), the stance icon at its bottom left, the
  special moves at its bottom right, the tutorial window 8 in from its bottom left; the
  subtitles, messages, tutorial lines and a conversation's choices at the cinematic stripes'
  top (720 - `_stripeH` 70); the location banner as far down the screen as the movie has it down
  the stage. On a screen wider or narrower than 16:9 the corners go out over what is seen
  beyond the stage, the damage vignette's sides go to its edges and along the whole of them,
  and a conversation's stripes reach the window's top and bottom. While a full-screen menu is
  up (`m_bDrawBlackStripesWhileActive`: the main and pause menus, the journal, a note, a store,
  the mission statistics) what is seen beyond the stage is black (the Global movie's
  `g_BlackStripes`, `stripes.rs`): the menus are pillarboxed, as roshan's research decoded.
- **Health, mana and the left hand** (`gauges.rs`, the HUD movie's `masterHUD_mc` and its
  `PlayerGauges` class): the top left as the original draws it — the health and mana shards
  (tilted 15 and 30 degrees) over their ink splashes, each filling from its base to the
  amount (tweened 0.45 s) with a pointer at the level and a glow that pulses (15-40% over
  2.25 s, 35-75% over 0.55 s once low: at most the HUD tweak's `m_LowHealthThreshold` 30 /
  `m_LowManaThreshold` 19, points of health and mana as the HUD's tick compares them, decoded
  from the executable, 0x00B97D40; the gauges then stay on screen,
  `m_bAlwaysShowPlayerInfoWhenLowOnHealth` / `_Mana`), and the left hand's power or weapon (`itemIcons`) beside them
  with its ammunition (a small UI material stands in for the shards' `mask_mc`). As roshan's
  r614/blink research read the movie and its native caller, what will come back by itself
  shows beyond the amount at half brightness (`maskRegen_mc`: health up to its regeneration's
  limit, mana up to the cap its last spending left). A shard raised by a whale bone charm
  (`Attribute_HealthMax`, `Attribute_ManaMax`), by Vitality, or by both grows by its frame
  (`upgd2`, `upgd4`, `upgd6`): a piece more at its tip, back, fills and outline, and its masks
  taller (the health's 1.04 to 1.13, 1.14, 1.23 times their 195; the mana's 0.85 to 1). A
  drink flashes its shard as the shard's `refill_mc` does (its colour transforms at the movie's
  30 frames a second: the health's white twice, then fading; the mana's blue-white twice), cut
  to the shard's own outline (the movie's mask is a vector shape; the glints crossing it are
  left out). The left hand's item sits on its disc (`itemIcons` at 65%, its count on the
  disc's plate), turned as the HUD's `SetPower` / `SetWeapon` turn it with what the game tells
  them (decoded from the executable, 0x00B9F6E0, 0x00B981F0): a power on its dark disc
  (`stop_pow`); on the light disc, its art dark, while it is held or on (`stop_pow_over`: each
  power's own test, Blink and Possession aimed or a host ridden, Bend Time running, Dark Vision
  on); a grey silhouette on the darkened disc without the mana for it (`stop_pow_empty`: mana
  below its cost, 0x00BF3060, or powers held back by a music box); a weapon out of ammunition
  grey on grey (`stop_empty`).
- **The pickup log** (`pickuplog.rs`, the HUD movie's `PickupLog` class): what Corvo picks
  up comes in at the right of the screen (its name and small item icon, `UI_ItemIcons_Small`,
  over a brush stroke; sliding in over 0.4 s), the older entries rise a slot and dim (60%,
  20%); each stays 2 s and fades over 0.4 s. (The running tally of coins and runes the
  rewrite used to show is off; `DH_TALLY=1` brings it back.)
- **Objectives** come up at the top right as they change (`New Objective`, `COMPLETED:`, the
  HUD tweak's titles), stay 6 s and fade, as the original's objectives window opens and closes;
  the journal keeps them (`DH_OBJECTIVES=1` keeps the list up). An objective's tasks start in
  the state each sets (`DishonoredTask.m_InitialState`, the class's `DTS_Active`; 1,158 tasks
  across the maps start `DTS_Inactive`) and come up as the scripts make them active. Before,
  every task started active, so the journal listed a mission's tasks before they were given, and
  Coldridge stalled: "Learn Lizzy Stride's location" never came up after "Enter Coldridge
  Prison", its script showing it only when it found it inactive. Given, an objective registers
  its tasks, and those starting under way raise their change to it (`DisSeqEvent_TaskStateChanged`
  "Active", as roshan's r614/blink research found the objective manager's registration does);
  setting a task to the state it is in raises nothing. Before, nothing was raised: The
  Loyalists' "Find Callista and Samuel's signal flare" never got its marker (its script sets it
  on hearing the task under way), so the mission could not be followed to its end, and the egg
  thief's briefing ("Get inside the mansion to begin your search for the six eggs.") never
  showed. A `DisSeqAct_SetTaskState`
  without a state sets the class's `DTS_Inactive` (as roshan's r614/blink research found; the
  scripts use it to retire a task), not active as before, and leaves the task hidden or shown as
  it was. The task actions (`DisSeqAct_SetTaskState`, `_SetTaskHidden`, `_UpdateTaskTarget`)
  touch only tasks of an objective given and under way unless they turn
  `m_bOnlyOnTasksInActiveObjectives` off (The Brigmore Witches' opening does, to complete a
  task of an objective given later), and tell the HUD only with `m_bShowHUDNotification`. An
  objective is completed with its last task (`m_bCompleteWhenAllTasksComplete`, the class's way;
  27 objectives turn it off, the prison's, the Tower's, the challenges') and told once, however
  often its script completes it after. `dhtool patch-objectives DIR` brings cooked maps' objectives
  up to this from their packages. Game messages show at the
  bottom of the screen like the movie's `gameMsg_mc`, for the HUD tweak's
  `m_fGameMessageDuration` (5 s); the scripts' tutorials (`DisSeqAct_SetTutorialMessage`) stay
  their `m_fDuration` while on screen, and unset (all but one) until the scripts hide them (its
  "Hide" input: Corvo crouches, leaves the ledge, the countdown moves on), fading as they go;
  both inputs at once (a gate's one output) show one not up and hide one that is, as the exe's
  activation takes them. Those marked `m_bForceDisplay` show while a cinematic hides the HUD
  ("Use your mouse to look around" over the Tower's boat ride, the challenges' briefings), and
  a camera fade darkens the view under the HUD, as Scaleform draws after UE3's canvas: the
  subtitles and such lines show over black. The game's own stay `m_fTutorialDuration` (10 s).
  The tutorial stack goes into saves as the HUD's save data writes it (each entry with its
  time left; its load clears the stack before reading it back), and the scripts' ops keep
  which of their lines are up: a loaded game shows the line it was saved with for the time it
  had left, a line until hidden still goes when its script hides it, and the start-up's or an
  earlier game's tutorials don't carry over.
- **Target cards** (`targetcard.rs`, the HUD movie's own `hud_tgt` clip, driven as its class
  `TargetNotification` does): when the scripts
  report a target's fate (`DisSeqAct_ShowTargetNotification`: assassinated, neutralized,
  rescued, spared), the card comes up at the top right: the target's portrait
  (`UI_portraits_objectives`) over a red cross, "TARGET ASSASSINATED" in large pale capitals over
  copies in the state's colour, and the name from the chapter target
  tweak (`m_TargetName`) in dark letters on a pale plate, falling into place one by one, with its
  sound (`UI_H_target*`), for
  `m_fTargetNotificationDuration` (5 s). It waits its turn with the objectives' popups: the game
  keeps both in one queue (0x00BAFE70) and starts the next once the last has closed. Before, the
  words were small and red, there was no cross and no plate, and "Objective Completed" lay over it.
  Script: `card KIND NAME PORTRAIT`.
- **The HUD's gauges** (`skip.rs`, the HUD movie's own `hud_skGauge_` and `hud_chGauge_` clips, as
  `InteractionGaugeBase` and its classes drive them): choking someone or turning a valve, a ring
  fills at the screen's middle, red or blue, `HOLD [key]` beside it and a glow pulsing behind; the
  skip gauge, `[F] Skip`, stands at the bottom left, where the lower stripe begins
  (`skipCutScene_mc` at the safe area's left, 720 - `_stripeH`), for as long as a scene can be
  skipped (`DishonoredPlayerInput`'s tick, 0x00AB0360), and fills as Use or Enter is held for
  `m_fSkipMatineeButtonTime` (1 s). (The wipe of the movie's `_mask_mc` is a small UI material.)
  Before, the skip gauge came up only once the button was held, with no word of which, and neither
  gauge in the middle had any words.
- **Skipping conversations**: what the original skips is the scene of a conversation that holds the
  player (`DisConv_Soiree` in one marked `m_bIsBlocking_Player`, 0x00CA96C0): the loyalists'
  briefings, Daud's assassins', the shrines, some 200 of them, but the boats' and arrivals'
  (`m_bIsSkippable` false, 113). The view goes black over a quarter of a second, the scene jumps to
  a quarter of a second before its end, firing its `OnSkipWhole`, and the view comes back as that
  plays out (0x00623B80, 0x006241E0); the line being said is broken off. Before, none of these could
  be skipped, only scenes with a camera of their own (kept: the original plays those out).
- **Conversations that hold Corvo** (`m_bIsBlocking_Player`: `StatePlayerMasterInDialog`, 0x00A73720):
  while one is had he stands where he is and only looks about, his hands are empty (sword, left
  hand and power put away, and drawn again after), a body he carries is put down
  (`m_bAllowPlayerToCarryBody` aside), the picture goes between the black stripes
  (`m_bUseLetterboxing`), the HUD is put away as in a cinematic, and no one sets on him. Before, he
  could wander off in the middle of a briefing, sword in hand, with the gauges, the crosshair and
  "choke" and "assassinate" over it. Checked against captures of the original: Daud's assassin over
  Slaughterhouse Row, Piero and Cecelia at the Hound Pits. The objectives' popups, the targets' cards
  and the places' names show through both (the HUD's mask doesn't name them).
  A skipped scene now fires the event keys it jumps over on the tracks that fire when jumped
  over (`InterpTrackEvent.bFireEventsWhenJumpingForwards`); its sounds and lines don't play. Then
  its `OnSkipWhole` output fires: what its scripts do when it is skipped. A scene marked
  `m_bIsSkippable` false isn't skipped. Before, a skip jumped straight to the end: skipping the
  Outsider's first meeting missed its `UnhidePlatforms` key, so the dream's platforms never
  appeared, and its mark's burn (`Tatoo_Appears`, `F_Firy_Amount`) was never set.
- **Security**: walls of light, arc pylons and the whale oil tanks that power them; rewire
  tools turn them on their owners. A guard on its rounds coming within 5 m of one (or of a
  watch tower) dead for want of oil, its tank taken or spent, remarks on it once
  (`DDH_NOTICE_BROKEN_STUFF`: "Hm, the oil must be gone.", "The oil in these things doesn't last
  long enough.", 136 voices; our reading of when, none said before). The scripts hear a tank's charge spent
  (`DisSeqEvent_WhaleOilBattery` "Charge Used", and "All Charges Used" as it runs dry: the
  Flooded District's refill theirs). Watch towers (`watchtower.rs`, `DisTweaks_WatchTower`)
  sweep the ground with their searchlight (the original `Regent_Light_Cone` beam from the
  head's `BeamOrigin_Socket`, the head and its gun and generator turning on the pole), alert
  on Corvo caught in it (chirp, the scripts' `DisSeqEvent_WatchTower` Activated /
  Deactivated), warn, and fire volleys of explosive arrows (`WatchTowerExplosiveArrow_twk`)
  at the tweak's cadence until he's out of sight for `m_fStateAttackTimeout`; without their
  tank they go dark, and looking into the beam up close blinds (the post-process graph's
  Blinded node): over Corvo's `m_fBlindnessAttackTime` (1 s to the full glare), his eyes recovering
  with `m_fBlindnessReleaseHalflife` (half the blindness gone each 0.5 s), none with
  `m_bWatchTowerBlinding` off; before, the glare struck at once and faded evenly over 1.25 s. Rewired, a tower turns its beam and arrows on its owners; the scripts can
  turn towers and pylons off, on or round (`DisSeqAct_WallofLightControl`,
  `DisSeqAct_DefenceTower`) and order a volley at something
  (`DisSeqAct_WatchTowerShootAtTarget`). As the tower's own code has it (decoded from the
  executable: its attack state 0x00A3C640, its ally tracking 0x00A3C370, its state change
  0x00A31280), each shot is a noise heard as a watch tower's attack (`m_AINoiseLoudness`,
  `EAINoiseContext_WatchTowerAttack`: danger); exploring, it turns its light on Corvo where one
  of its own sees him (`m_AllyAttentionLevelToTrack`, busted on the city's towers); its lamp
  glows while lit (`ps_WT_SearchLight_on`) and red while alerted or firing
  (`ps_WT_RedLight_On`); and its motors sound as the head turns and the light nods
  (`Snd_Rotating_Tower`, `Rotating_Light_Mvt`, their RTPCs with the speed). Alerted, it keeps
  its beam on Corvo only while it sees him; lost, it holds on where it saw him last and sways
  across the line to it, frantic (its attack state's aim moved sideways by
  sin(2 pi `m_fFranticSpeed` t) `m_fFranticRandomRange` a second: 0.5 Hz, 10 m/s on the
  city's towers) until `m_fStateAttackTimeout` sends it back to its sweep. `DH_TOWER_LOG=1`
  traces them.
- **Gadgets**: grenades and sticky grenades, springrazors, incendiary bolts and explosive
  bullets with the original blast radii, arming times and effects; level pickups give the
  ammunition type their tweak names. Valuables carry their tweak's name and worth ("Take
  Tyvian Ore", `m_Quantity` coins).
- **Lighting**: the original light maps, the dominant lights through their signed
  distance-field shadow maps, the levels' runtime point and spot lights drawn with each
  material's own light-pass shaders (`DH_NO_DYN_LIGHTS=1` turns these off), each level's
  reflection cube (`WorldInfo.mSceneReflection`) on the surfaces that reflect it, and the
  characters' shadows from the dominant directional light (UE3's light attenuation buffer,
  from a shadow map of the dynamic objects). The dominant spot and point lights that cast
  dynamic shadows (`bCastDynamicShadow`: 1-22 a map, the interiors' lamps) cast the characters'
  and props' shadows too: each has a Bevy light rendering their shadow map while it is one of
  the four nearest the view whose reach takes it in and holds a character or prop to shadow
  (a light's shadow views cost whether or not anything stands in them), and the original
  shaders' pass for that light finds it among the fragment's clustered lights and reads its
  shadow as the light attenuation (`DH_NO_DOM_SHADOWS=1` turns them off; `DH_DOM_SHADOW_LOG=1`
  logs the lights casting them; `DH_DYN_SHADOW_DEBUG=1` shows each pass that finds its light
  as fully shadowed, `=2` anything its map shadows as black). Gameplay lights (explosions, burning bolts) light
  the world through the same light-pass shaders, and characters take the passes of the runtime
  and gameplay lights near them (as UE3's light environments add the dynamic lights);
  `DH_NO_PART_LIGHTS=1` turns the characters' off. Characters' ambient light comes from the
  Lightmass volume samples, bucketed on 4/32/256 m grids by their reach: some levels have
  samples hundreds of metres wide, and one grid took the Flooded District 20 s to load.
  `DH_SPAWN_PROFILE=1` times each phase of a level's spawn.
- **Fog**: every `DisFog` layer of the map, drawn as the original's full-screen pass
  (`FDisFogPixelShader`): from the scene depth, the stretch of each view ray inside a layer's
  height band ramps, linearly or through the layer's LUT, to its opacity between its near and
  far planes, sparing the sky beyond its no-fog plane; sun layers glow towards the sun. Up to
  four layers at once, as in the original (interior layers join when there's a roof
  overhead); level scripts switch layers and streamed-out levels take theirs. Under water,
  the water's own fog hangs from its surface. A layer with a transition (`bCustomTransition`: 23, the
  Hound Pits at dusk among them) thins as the eye rises over the last `fCustomTransitionHeight`
  (2.5-50 m) below its top, and is gone above it (the fog pass's own rule, 0x00836D10 and
  0x0081C940, decoded for this rewrite); before, it hung whole at any height. `DH_NO_FOG=1` turns it
  off.
- **Swimming**: the levels' water volumes (`DishonoredWaterVolume`): Corvo swims at the
  surface and dives along his view (jump rises, crouch sinks, sprint strokes faster;
  `StatePlayerMasterSwim`, `WaterSpeed`), the arms play the original swim strokes, currents
  carry him, he holds his breath for 30 s (`m_fApneaMaxDuration`, a gauge under the mana
  bar) and drowns after (the drowning step is read as a tenth of his health); going in
  splashes by speed with the volume's sounds and effects, and under water its colour grade,
  fog and sound loop take over. Climbing out is a mantle.
  Under water each of his arms' strokes pushes him on (`DisNotify_SwimStroke`, now cooked:
  0.65-0.79 s into `Empty_SwimN`, `_E`, `_S`, `_W`): for `m_fStrokeTime` (0.3 s) he speeds up at
  `m_fMaxSwimAccel` (40 m/s²) toward `WaterSpeed` and glides back to `m_fMaxSpeedNoStroke`
  after, as roshan's r614/blink research decoded the swim's acceleration; at the surface there
  are none (`m_bConstantSpeedAtSurface`). Before, he glided at one speed in time with nothing.
  (A scripted run no longer saves the settings, `DH_SAVE_SETTINGS` to keep them: a test of the
  options menu had left Forward bound to the down arrow for the runs after it.)
- **Carrying bodies**: the unconscious and the dead (Hold [F] Carry: [Use] held 0.3 s on the body,
  the use state's hold for an interactable's alternative use, `DisTweaks_PlayerInput`'s
  `m_fAltInteractActivateTime`, as roshan's r614/blink research decoded it; before, a tap lifted
  it, though the line said to hold, and a tap meant for its pocket could lift it instead; one held
  on from a drop lifts nothing), carried over the shoulder
  with the original carry clips (`Ply_Empty_CarryCorpse_as`; the body plays the matching
  `Corpses_CarryCorpse_*_Slave` clips in step, drawn with the view model), slower
  (`GroundSpeedCarryingCorpse`) and without sprinting or the sword; [F] or attacking puts the
  body down (the original drop clips: the carry has no throw, as roshan's r614/blink research
  found it, the HUD's corpse-throw text never shown). The body leaves his shoulder where the
  drop clip lets it go (`DishonoredNotify_ReleaseCorpse`, now cooked: 0.17 s into
  `Empty_CarryCorpse_DropNoMove_Master`, 0.5 s into `_DropLow_Master`), falling from there as
  his arms finish the clip; before, it rode the whole clip down and was let go only as it
  ended, up to 1.1 s. A won chokehold's body is lifted
  straight from the hold with Use held 0.2 s through its Win (`m_fHoldTimeForAutoCarry`:
  `Sword_Choke_CarryCorpse_Master`, the body's `Generic_Choke_CarryCorpse_Slave`). The level
  scripts hear of it
  (`DisSeqEvent_Corpse`: picked up, dropped, discovered by a guard; the guard who finds it runs
  to it and looks it over, `Sword_CorpseCheck`, before searching about), and an unconscious body
  that ends up in water drowns (a kill).
- **Bodies found as the original finds them** (`npc.rs`; decoded from `Dishonored.exe` for this
  rewrite, the attention's simple record of a body, 0x00B50030 and 0x00B4BFC0):
  - A body is seen in the character's vision cones with a clear line, once the curve of its
    nearness in that cone (`m_CorpseVisTuning`) plus the body's own light reaches
    `m_fCorpseVis_VisLevelToSeeCorpse` (0.35). In the dark that is within 10.8 m ahead and
    5.2 m aside. A lit body is seen as far as the cones reach (35 m and 17 m).
  - The body's light is Corvo's own light measure taken where it lies, normalised by the map's
    vis settings (`Modifier_CorpseVisibility`). A death as it happens is seen at the lower
    `m_fCorpseVis_VisLevelToSeeDeath` (0.025).
  - Found at once, with no build-up. Each character finds each body once: the dead and the
    knocked out alike, never one Corvo carries.
  - Guards take a body of their own side, or a civilian's (`m_bProtectNeutrals`). Civilians
    panic at any body.
  - Anyone finds bodies, whether or not it may panic at them. A body of the finder's side (a
    civilian's, to a civilian) makes Corvo its enemy, counts as found in the statistics and
    tells the level scripts (0x00B40740). A servant finding one runs from it
    (`m_WitnessCorpse`) instead of looking it over.
  - The guard who looks a body over marks it handled (`m_bCorpseHandled`), with the bodies of
    its side it sees then. Others pass them by, but those with `m_bReactToHandledCorpses`
    (the civilians) don't.
  - Those with `m_bIgnoreAllCorpses` (Daud's assassins, Granny Rags, Griff, Samuel and others)
    take no notice of any.
  - Corvo unseen (in a host, or `notarget` in tests) only stops them seeing him. Bodies are
    found as ever.
- **Corvo seen carrying a body** (`npc.rs`; 0x00B304D0 and 0x00B42610..0x00B42730, decoded from
  `Dishonored.exe` for this rewrite):
  - Coming into a guard's sight with a body on his shoulder makes it suspect
    (`m_bEscalateSuspicionIfSeeAnyCorpse`: its suspecting profile until a search ends).
  - Civilians with `m_bBecomeEnemyIfSeeCorpseCarry` take him for an enemy then, unless on his
    side. A line of sight is enough.
  - One neither his enemy nor of his side that comes to bust him with a body on his shoulder
    (the guests and guards of Lady Boyle's party, say) turns on him if the body is of its side,
    or a neutral's it protects (`m_CarryAllyCorpseResponse`, Hostile). A neutral's or an enemy's
    body it only remarks on (`DDH_NOTICE_CARRYING_*_CORPSE`; none of the shipped voices has
    lines for them).
  - Each answer is now its brain's own (`m_Response_CarryAllyCorpse`, `_Neutral`, `_Enemy`).
    The Lighthouse's guards and Havelock have them off and say nothing. Brisby and the soirees'
    restrained guests only remark, even on a body of their side. Before, every such character
    answered as the class does.
- **The search follows Corvo's crumbs** (`crumbs.rs`; `DishonoredSearchCrumbsComponent`, decoded
  from `Dishonored.exe` for this rewrite):
  - One proxy for where Corvo might be, shared by every searcher. Every noise he makes and every
    tick of a fight with him set it on him, held there a second. Seeing him doesn't.
  - Every 0.8 s it wanders on from there as he might have gone: the way it last went, turned up
    to 60 degrees, 5-10 m a step, stopped by the walls. After a long step it heads straight at
    him one time in four (`m_fChanceOfPsychicSearch`).
  - Ahead of it lie up to 25 crumbs, 8 m apart, each lasting 150 s.
  - A searcher goes to a crumb taken at random within its tether, which no other searcher then
    takes. With none left, it heads 5-10 m back toward its post. The search has no timer: it
    ends when its attention falls below the Investigate stop (12 s unsuspecting, 27 s
    suspecting, 47 s after a fight).
  - An investigation it can't finish: where Corvo is out of reach more than 5 m above, it stares
    up there (`StareAtUnreachable`), 5 s while he stays unseen, ended once he is 5 m from that
    spot. Otherwise it stands 0.5-1 s, then searches on.
  - The watch points and the random spots about where he was lost that it went to before are
    gone. `DH_SEARCH_LOG` logs the crumbs and the searchers' picks.
- **Suspicion, as the original's brain keeps it** (`npc.rs`; decoded from `Dishonored.exe` for
  this rewrite: the brain tick 0x00B24340, the attention reactions 0x00B36680):
  - Two levels, unsuspecting and suspecting, apart from what a character is doing. Its
    attention profile against Corvo is its level's. Suspecting, a guard's attention leaks
    slower (0.015 a second, not 0.025), it investigates from 0.5 (not 0.6) and keeps on to
    0.1 (not 0.3), and it walks its rounds with its sword out in its patrol stance. It says
    `ESCALATE_SUSPICION_LEVEL` as it steps up.
  - What makes it suspect: a body found, Corvo seen carrying one, an alarm heard or being
    sent to ring one, being struck, an ally seen fighting, Corvo seen or touched once its
    attention is at investigating, arriving after him from another level, a scripted search,
    `DisSeqAct_AISetSuspicionLevel`, its spawner's `m_SpawnAtSuspicionLevel`.
  - Nothing brings it back down but the level scripts (`DisSeqAct_AISetSuspicionLevel` set to
    unsuspecting): no timer, not a search's end. Saved with the game, as are the bodies guards
    have looked over (`m_bCorpseHandled`), so a reload doesn't send them to find those again.
  - A search heard of keeps the unsuspecting profile: it ends sooner (about 12 s).
  - Taken aback (`DART_Surprise`), while unsuspecting: one that sees or hears a death with its
    attention at investigating at most, or that Corvo bumps into once its attention is at
    investigating, says `COMBAT_SURPRISED` ("What the...!"). Bumped into, it also suspects.
    It is taken aback in its body too (`DisNPCAnim_Surprised`), turning from the side the death
    or the bump came from: front, back, left or right, sword drawn (`Sword_Surprised_*`),
    empty-handed (`Empty_Surprised_*`) or drawing as it starts (`Empty_SurprisedDraw_*`, the blade
    to its hand at the clip's mark), and holds still until its clip's `DisNotify_EndSurprise`
    (now cooked: 0.36-0.75 s). Before, only the line was said and it walked straight off.
  - Looking into something, it turns to it and waits its search's reaction
    (`m_SearchReactionDelay`, 0-1 s) before setting off. It counts as come to it within 2.5 m
    (`m_fProximityThresholds`, 250 uu). A body is 1.6 m: the original's 100 uu can't be
    reached with the body lying in the way. A tallboy looks into anything from 10 m
    (`TweaksBehavior_Search_Tallboy`'s 1000 uu); before, it came as near as a man on foot. After
    a blast by the flooded gate one walked for 8 s and stopped 10.0 m from it.
  - Bark and conversation branches on suspicion (`DisConv_CheckSpeakerSuspicionLevel`) read
    this level, not whether the speaker is busy looking or fighting.
- **Lines that call the others** (the dialog hooks' flags, 0x01471D0C and 0x00C9BB50, decoded
  for this rewrite). A line said carries a call to the others of the speaker's side (or
  neutrals it protects); no line, no call:
  - The combat lines (threats, attacks, cries, begging, panic, going to ring an alarm,
    taunts out of reach, the Overseers' and thugs' calls, `SEARCH_FIND_ENEMY`) carry a cry for
    help heard 25 m off (`m_BattleLoudness`).
  - The search lines (`SEARCH`, `SEARCH_GROUP`, `ATTENTION_INVESTIGATE`,
    `ATTENTION_TRACKTARGET_BEGIN`) carry a search request to 25 m (`m_SearchLoudness`): those
    who hear it look into where the caller thinks Corvo is, at a walk, their attention at
    least at investigating. One already looking there passes it by.
  - `ATTENTION_NOTICE_BEGIN` carries a notice to 8 m: they turn to look there.
  - How far each raises its hearer's attention is now its attention tweak's own
    (`m_IncreaseForSearchRequest`, `m_IncreaseForNoticeRequest`: a guard's to investigating and to
    turning to look, as written out by hand before; others as their tweaks say).
  - A searcher come to its spot looks it over (its check's 10 s cooldown permitting) and tells
    those within 20 m. One investigating the same spot (within 2.5 m) gives up its own look
    and searches on, a body it went to handled all the same (`SearchReachedProxy`).
  - One answering a search request says so (`SEARCH_FROM_ALLY`). A voice with no line of its own
    for that answers with its line to an ally who saw, or who heard (`SEARCH_VDETECTION_FROM_ALLY`,
    `_ADETECTION_`: "What is it?", "See something?"); 59 of the 173 voices with those have no
    `SEARCH_FROM_ALLY` and kept quiet before.
- **Allies seen** (`npc.rs`; 0x00B435F0, decoded for this rewrite). A guard newly sighting one
  of its side reacts to what that one is doing, once a sighting:
  - fighting: it suspects and joins in (before, only those within 10 m as the fight began did);
  - searching: its attention rises at least to turning to look, or to investigating once
    suspecting, where the searcher thinks Corvo is;
  - panicking: it suspects and looks there the same.
- **Assassinations**: attacking someone unaware of Corvo (from behind, or anyone who hasn't
  noticed him) plays the original paired clips by the side he takes them from — front, back,
  left or right; slow and deliberate while sneaking, quick otherwise, and their own variants
  with a body on his shoulder (`Sword_Ready_Assassination_<Fast?><Side><_CarryCorpse?>_Master`
  with the victim's `Generic_Assassination_..._Slave`). The victim is turned and set where its
  clip's `anchor_jnt` puts Corvo (a metre or so behind, before or beside it) and Corvo holds
  still for his clip until it frees him (`DisNotify_AnimStateUnlock`, now cooked: a quick
  one's 0.89-1.09 s of its 1.43, a drop's 1.6-1.8 s of 2.23, a beheading's 0.5 s), the clip
  playing on to its `DishonoredNotify_AnimStateExit` (its slow motion and the victim's severing
  with it). Before, he was held to each clip's very end, half a second longer after a quick
  kill. The targets and nobles die their own dramatic deaths instead
  (`Sword_DramaticDeath_Front_Campbell_Master` / `DramaticDeath_Front_Campbell_Slave`, Havelock,
  Martin, the Pendletons, the Lord Regent, Daud; `..._Back_A` from behind).
- **The view's shake** (`player.rs` `CameraShake`): the eye's place on `DishonoredCamera_Shake`'s
  spring (`m_StabilityConstants`: springiness 1200, damping 12), jolted by Corvo's blade striking a
  wall (`m_fCamShake_OnHitEnv` 200 uu/s), his swing parried (`m_fCamShake_OnParry` 175) and a blow
  he blocks (its damage times `m_fBlockCameraShakeScale` 6); each jolt a push in a direction at
  random (our reading of the shake's input), a few centimetres that settle in a fraction of a
  second.
- **Swing trails** (`trails.rs`): the swings' clips mark when a blade trails (`DisNotify_Trails`:
  from its time, so long, on the small, fast and dodging attacks of Corvo and of the
  characters). The swords' melee extents give the trail (`Sword_Trail`, an AnimTrail emitter:
  the Tracer material, additive, its lifetime and colour and alpha over life). It is drawn as a
  strip between the blade's ends (each sword's `BladeExtent_BL` / `_UR` sockets) where they swept,
  each sample fading over that life: in the first-person view for Corvo, on his own clock; in
  the world for the characters, on theirs. `DH_TRAIL_LOG`; `DH_TRAIL_SHOT=<dir>` saves a
  screenshot mid-swing (tests).
- **The levels' dead in their poses** (`npc.rs`, `dhcook`). A spawner that makes its character
  dead (`m_bSpawnDead`) names the pose it lies in (`m_DeadPoseAnimName`, of its
  `m_pDeadPoseAnimSet`): on its back (`Corpses_DeathPose_OnBack1`-`3`), slumped against a wall
  (`_OnWall1`-`5`), sitting (`_Sit`), a mother holding her child (`_HoldingFemale`), a drunk
  asleep (`Corpses_SleepPose_Drunk`), the overseer dying in the sewer (`Overseer_Sc_Dying_Loop`),
  Martin and Pendleton at the Lighthouse (`..._Lighthouse_Death_Loop`). 102 such spawners across
  the campaign and both packs. Before, the cook read neither field. A corpse type
  (`Pwn_Dead_NPCs`: its only set its corpse poses) found no standing or walking clips, so it was
  given no animation at all: the dead of the prison's sewers, the streets, the Kaldwin Bridge,
  the Tower's return, the Flooded District, the Lighthouse and the packs' maps (18 maps) stood
  upright in their bind poses, arms out. Now the pose's set joins its
  type's sets, the body lies, sits or hangs in its spawner's pose held at its end (a dying
  loop plays on), and it keeps that pose rather than falling limp until it is moved; it can
  be picked up and carried as before. One without a named pose lies on its back.
  A type is one of the dead by the types it derives from too (`DLC06_PwnBody_Eaten` from
  `PwnDead_Base`): the half-eaten bodies of The Knife of Dunwall's slaughterhouse stood in
  their bind poses, as living characters with nothing to play. (`poses [D]`, a test command,
  lists the characters within D m left unposed; across every map at the start none now are,
  but for those beyond 80 m, which stop posing as they should.)
- **Ragdolls** (`ragdoll.rs`): each pawn's physics asset (`m_pPhysicsAsset`: its
  `RB_BodySetup` boxes, spheres, capsules and convex pieces on their bones; its
  `RB_ConstraintSetup` ball joints, their frames in each bone (positions at physics scale, a
  fiftieth of a unit) and swing / twist limits) is cooked into `scene.ragdolls`. A death or a
  knock-out goes limp where its clip says (`DishonoredNotify_Ragdoll`, near the end of the deaths,
  the assassinations, the wind blast's stagger; else at the clip's end), the bodies keeping the
  clip's motion. The blown away go limp at once (Wind Blast's push, a blast away from its centre),
  and so do bodies Corvo drops from his shoulder (brought back to this side of a wall he
  stands against). The bones follow the bodies, and the character's own place follows its hips.
  Once still the bodies are put away and the bones kept where they lay, in saves too. Blasts and
  Wind Blast push bodies already lying there. Picking one up gives it back to its clips; the
  unconscious who land in water drown. The bodies meet the world and loose props, not Corvo or
  the living. Pre-placed corpses drape over what is under them. One knocked off its feet that falls
  further than its `m_FallingDeathHeight` (the characters' 750 uu: Wind Blast off a roof, a blast off a
  walkway) dies of the fall where it lands, Corvo's kill; before, every one got up again. An
  unconscious body that falls further than `m_fSafeFallDistAfterCorpseDrop` (300 uu: dropped or thrown off
  a balcony, our reading of it for any unconscious fall) dies of it too; before, it slept on.
  `DH_RAGDOLL_LOG`; script `launch VY [NAME]` flings a character up at VY m/s.
- **Feet on the ground** (`feet.rs`): characters within 30 m standing or walking on stairs and
  slopes put each foot on what is under it (a ray down from the foot, from
  `m_fMaxFootIKCastHeight` above). Their hips drop for the lower foot, each leg bends to its foot
  (thigh and shin in the knee's plane) and the foot turns to the slope, all eased. The clips
  say when (`DisNotify_FootPlacement`, including those fired as a clip starts and ends: a kick
  turns it off as it starts and on as it ends, and that holds into the next clip).
  `DH_FEET_LOG`; `DH_NO_FEET` turns it off for comparison.
- **Lines cued by the clips** (`barks.rs`): the clips' `DishonoredNotify_FireDialogHook`s
  (`eDisDialogHookAnimNotify`: the dying's cry, the stealth kill's gasp, a taunt with its
  gesture, the confusion after possession, a weeper's moan, the hurt) speak the voice's matching
  hook as the clip reaches them. A death waits for its clip's cry (else cries shortly after),
  once.
- **What the characters say as things change** (`barks.rs`, their voices' dialog hooks): besides
  noticing, threatening, losing Corvo, hurting, dying and victory, a civilian starting to run
  says its `PANIC_START` (`FLEEING`), a guard set alight `COMBAT_IMMOLATED`, off to a bell
  `ALARM_GO_TO_RING_ALARM`, a grenade by it `ESCAPE_IMPENDING_EXPLOSION`, Corvo's magic before
  its eyes `MAGIC_WITNESSED` or `MAGIC_DISAPPEARED` (see *Corvo's magic seen*); losing him in a
  fight, it lowers its sword to its patrol stance,
  `Sword_SwordToPatrol`, and looks about, `Sword_OutOfSight`, standing for both: the original's
  `DisNPCAnim_SearchLostTarget`, where something noticed is looked into with `PlayerCheck`,
  `DisNPCAnim_ReactToNoticing`; searching or looking into something it keeps that patrol stance,
  its sword in hand, drawn into it with `Sword_Patrol_Equip` (`DisNPCAnim_EquipToSearch`) and
  raised from it to fight with `Sword_Patrol_PatrolToSword`, drawn straight to fight with
  `Sword_Equip`, `DisNPCAnim_EquipToCombat`), finding him again in a search
  `SEARCH_FIND_ENEMY`, and going to look again `ATTENTION_INVESTIGATE`. Also `FALLING` as one
  falls (faster than 6 m/s down), `COMBAT_STEALTHKILL_PROJECTILE` for one killed unaware by a
  bolt or bullet, `PATROL_ATTACK_RATSINGLE` stamping on a rat, `COMBAT_RANGED_BEGIN` as a
  pistol is aimed, and the weepers' own: `WEEP_NOTICED_TARGET` as one turns on him, then
  `WEEP_FOLLOWING` as it follows and `WEEP_STAND_STILL_WEEPING` standing, every 2-5 s
  (`m_fFollowingBark`, `m_fStandStillWeepingBark`). With others of its side within 10 m, its
  threat, losing Corvo and calling off a search are its group's lines (`COMBAT_THREAT_GROUP`,
  `COMBAT_LOST_GROUP`, `SEARCH_STOPHUNTING_GROUP`). Each hook is the one its node answers
  (`m_HookEnum`): the voices' `DisConv_Hook_*` nodes used to be lumped by their class, so a
  guard on patrol muttered search lines ("Let's find the little shit"). On its rounds or
  standing guard a character mutters its `PATROL_MISC`, asked for all the while from 12 s after
  anything else took it (`m_fBarkInhibitionDuration`) and paced by the manager (its refire, 5-12 s),
  as roshan's r614/blink research read the ambient barks' tick (before, every 15-45 s and only
  within 12 m of Corvo), and passing another it may stop to talk (`PATROL_MISC_GROUP`: see "Characters
  talk to each other"); noticing something
  `ATTENTION_NOTICE_BEGIN` (its `Hook_Notice` way by how: seen, heard, or a danger heard, the third
  of which the guards' voices leave unsaid, as roshan's r614/blink research decoded 0x00cac450;
  before, a danger heard took the "Heard something..." way), a notice come to nothing `ATTENTION_NOTICE_END`, finding a body
  `SEARCH_DETECT_CORPSE` (its `Hook_DeathMode` lines for a dead one, "A body! Murder!", or one
  knocked out, "Hey, wake up!") and a death before its eyes `SEARCH_WITNESS_DEATH` (one a wall of
  light burnt away `NOTICE_DEATH_BY_WOL`, "By the Outsider!", 108 voices; our reading of the
  hook's name); a guard
  going to look says what set it off (Corvo seen near, within `m_fVisualDetectionRatioNear` 0.3
  of its sight, `SEARCH_NEAR_VDETECTION`, or far `SEARCH_FAR_VDETECTION`, or heard
  `SEARCH_ADETECTION`, a danger heard, a blast or a shot, `SEARCH_ADETECTION_DANGER`, "What the...
  !", 174 voices; neither said before), a search begun `SEARCH`, an enemy it can't see `COMBAT_THREAT_OFFSCREEN`,
  and giving up after a body `SEARCH_GIVEUP_POSTCORPSE`, after Corvo seen `SEARCH_STOPHUNTING`,
  after a sound looked into `SEARCH_MUSTHAVEBEENARAT` (the cause each transition names, as
  roshan's r614/blink research laid them out); turning on Corvo with others of its side within
  15 m not yet fighting, a call for help (`COMBAT_HELP`: "Assassin! Help!"), joining a fight it
  can't see `COMBAT_HELP_FOUND` ("Where is it?"); fighting him with no way to him over the
  navigation mesh (up on a ledge or a roof: the original's reachability, a path to him), a
  taunt after 2 s and every 8 s (`UNREACH_TAUNT`: "Come a little closer."); the fight losing
  him `COMBAT_LOST` ("Lost him!": only a fight of 2 s or more, the city guards'
  `m_fMinTimeInCombatForCombatLostBark`; before, any), or after he was out of its reach `UNREACH_GIVEUP` ("Where
  did you go?!"), and the search after it given up `SEARCH_STOPHUNTING` ("You got lucky this
  time!"); a suspicion-level
  hook says the lines of its output for whether the speaker suspects anything, a notice those
  for whether it saw or heard, and a branch on who set it off takes its way for Corvo. From
  there the line is walked to as the original walks the hook's graph: weighted random and
  in-turn branches as the conversations' (`m_Branches` percentages, keeping unique), the
  speaker's suspicion (`DisConv_CheckSpeakerSuspicionLevel`), its story group
  (`DisConv_SpeakerInStoryGroup`: a city guard's lines, a lower guard's), time limits and the
  story's state; a way that leads nowhere says nothing.
  Who gets to speak is the barks' manager's (`DisConvGlobalMan`, as roshan's r614/blink research
  decoded it; its figures read from `Default__DisTweaks_ConvSettings`, the hooks' rows from the
  executable's table): each frame's requests go out by fire group, the most important first
  (gameplay, combat, alarms, threats, cries, ... down to casual chatter), speakers within 20 m
  (loud) apart from those further off, the nearest first with a little chance, while the group
  has room (one threat at a time, five combat lines, three casual) and so do all (five at once
  near, five far), from no further than 50 m. A line ended shuts its group a moment (casual 3 s,
  agitated 2.5 s, attention 0.2 s), a speaker says a hook again only after its refire (patrol
  chatter 5-12 s, a search 8-12 s, a threat 5-13 s), and a request not taken that frame is
  dropped. A speaker mid-line starts nothing new unless the hook interrupts (a cry, a death)
  and the line playing lets it. Fighting Corvo in its sight, a guard asks for its threat all the
  while, as the original's combat barks do, and the manager paces them; each blow it starts
  grunts its attack line.
- **Finishers** (`DisTweaks_Fatality`): the counter after a parry, the Blood Thirst strike and a
  sword blow that kills as a slow-motion finisher play the original paired finishers
  (`Sword_Ready_Fatality_<Front | FastFront>_*_Master` with `Generic_Fatality_..._Slave`, a
  target's dramatic death for a target; a beheading one time in four: see Beheadings), set up as
  the assassinations are. They are paced as the sword's tweak has it (roshan's r614/blink
  research decoded the rules): a killing blow is a slow-motion finisher three times in four
  (`m_fSlomoFinisherRandomChance`) when the victim is the one foe on Corvo, not within 30 s of
  the last (`m_fMinTimeBetweenRandomSlomoFinisher`), else a short fatality; a finisher is a full
  one (`Front`) with no more than that one foe, no Bend Time, and its 4-8 fast ones
  (`m_NumFinishersBeforeSlow`) spent or 90-120 s (`m_fTimeBeforeSlow`) gone since the last full
  one, else a fast one (`FastFront`). Their slow motion is the clips' own
  (`DisNotify_BendTime_Ranged` stretches: Corvo's and the world's time scales, eased in and
  out): the dramatic deaths' always, the finishers' (`..AdrenalineBendTime..`) for a Blood
  Thirst kill or a slow-motion finisher as the `Kill Cam Mode` option has it: Off never, Normal
  one time in ten (`m_fChanceSlomoFinisherWillBeNormalSpeed` 0.9), Frequent always.
  A mission target killed otherwise (`m_bIsDramaticAssassinationTarget`: High Overseer Campbell,
  Teague Martin at the lighthouse, the trials' marks) dies in slow motion, the world and Corvo at
  0.1 for 2 s of real time, in and out over 0.1 s (`DisTweaks_PlayerPawn_Combat.m_DramaAssassinationParams`),
  once, when the killing blow's damage type is a dramatic one (`m_bDramaticSlowmo`: the blade's, a
  shot's or a bolt's, Wind Blast's, a bite's; an assassination plays its own dramatic death, a
  blast none; our reading of the flag). Before, they died at speed.
  *Short fatalities*: a killing blow that isn't a finisher, on someone facing Corvo whose armour
  doesn't take it, is played out with its victim (the sword's `DisTweaks_MeleeAttackPlayer`:
  `m_ForehandKill_Synced` / `m_BackhandKill_Synced` at `m_fChanceOfSyncedAttack`, 1). His
  forehand's states, `ShortFatality_ForehandA` / `B`, are `Ready_Fatality_SmallFront_Right_A` /
  `B_Master` in his animation tweaks' state table, the backhand's the `Left` ones; the victim's
  `DisNPCAnim_ShortFatality_Forehand` / `_Backhand` (`DisNPCAnimDefinitions` entries 93 and 94)
  play the matching `Generic_Fatality_SmallFront_<side>_<A|B>_Slave`, with their blood, dying
  cry and fall. Corvo is held for the 1.3 s of the clip. When it plays (the blow lands and would
  kill) is our reading. Before, such a blow was an ordinary hit and the victim fell on its own.
  Blood: the contact system's sword against a body (`Pfx_BloodMotion` spurting along the blow,
  held to the body; within 5 m one time in three `blood_light` on the lens) on every blade hit,
  and in the finishers and assassinations at their clips' own moments
  (`DishonoredNotify_PlayerMeleeWeaponHitFlesh`), with their blood on the lens
  (`AnimNotify_CameraEffect`).
- **The crossbow's kill cam** (`killcam.rs`, `DisCamera_FollowProjectile` with the crossbow's
  `m_KillCamSettings`): a bolt that will kill (`Twk_Proj_Arrow`'s `m_bKillCamEnabled`; the
  shot's damage against what the victim has left), when the `Kill Cam Mode` option takes it,
  is followed from just behind (`m_Offset`, pitched down a little) with a 30 degree view as the
  world slows to a tenth; after 7.5 m (`m_fCameraStopDistance`, 750 units, at the world's scale;
  before, 14 m) the camera holds and watches it strike, the world at 0.6
  for a second and a half, and then the view is Corvo's again. The HUD and his hands are put
  away meanwhile. It follows only a victim at least `m_fCameraFollowMinDistance` (8 m) off; on
  the Normal setting, the last foe always, others at the crossbow's `m_fChanceToCameraFollow` (one
  in five; before, one in three, for a victim at any distance).
- **Drop assassinations**: attacking while falling onto someone kills them from above, with
  the original paired clips by side (`Sword_Ready_Assassination_Drop*_Master` /
  `Generic_Assassination_Drop*_Slave`); the body breaks the fall, and the Falling Star charm
  gives mana (`DropAssassinationManaBonus`). Down on the body, Corvo is held as his clip plays until
  it unlocks him (its `DisNotify_AnimStateUnlock`: 1.84 s front, 1.79 back, 1.77 left, 1.59 right),
  neither moving nor striking meanwhile; before, he could walk off and swing again as it played.
  The six clips that bring the view to a pitch of their own (`DishonoredNotify_CameraPitchTarget`:
  these four, the hard landing `Generic_JumpLandBig` and the knocked down's finisher
  `Sword_Ready_Fatality_KnockDown_Master`) take the look there from wherever it was, from the clip's
  start to the notify (0.1 s and -23° to -36° for these, 0.39 s and -67° for the landing, 0.27 s and
  +13° for the finisher), and then leave it to the player. The targets are the camera bone's own
  pitch as the notify fires, within a few degrees; the even blend up to it is our reading. Before,
  the clip's turn was laid over the look as it was: falling with the eyes on the victim turned the
  view past Corvo's feet. `dhtool patch-pitch <dir>` gives cooked maps the notifies;
  `DH_PITCH_LOG=1` logs the look as it is brought.
- **Chains**: the levels' hanging chains (`DisClimbable`) can be climbed: walk or jump into
  one, forward and back climb it, jump lets go (or mantles onto a ledge), crouch drops; the
  chain rattles as Corvo climbs, a step's sound once more than `m_fClimbingSoundMinDelay` + (`Max` -
  `Min`) x |pitch| / 90 degrees has passed (0.3 s looking level, 1.8 s straight up or down, as roshan's
  r614/blink research decoded the climb state); before, every 0.55 s.
- **Objective markers** (Options > Objective Markers, `markers.rs`): the HUD movie's
  `objectiveMarker_primary` (a downward chevron) over the target the level scripts give each
  visible active task (`DisSeqAct_UpdateTaskTarget`; a character is followed, one who is down too, a standing one of the same spawner first: before, the marker of someone to be carried went back to their spawner as they passed out, in Coldridge two floors up; what the scripts destroy, `SeqAct_Destroy`, takes its marker with it, where before a captive freed in Daud's base left his at the place he was held), as the HUD
  tweak's `m_TaskMarkerSettings` place it — 10 units above, 90% far off growing to 150% near,
  fading out within 10 m — with its target's name (`m_TargetName`: "Havelock", "Sewer Hatch",
  set once as the exe's marker does; it shows no distance) on the description's brushed
  backing while it is near the middle of the screen (`m_fMarkerFocusDistance`); off screen it is not shown
  (`m_bKeepBBInMarkerArea`). A target's vanish preset (`m_MarkerVanishPreset`, the HUD tweak
  `Twk_InGameUI.Twk_GFxMoviePlayerHUD`'s `m_TaskMarkerSpecificSettings`) fades it otherwise:
  `VeryClose` only within the last 4 m (a whale oil receptacle, Emily), `Never` not at all
  (Granny Rags' furnace, the Boyles). `DH_MARKER_LOG=1` logs where they point and how they
  fade.
- **Mission openings**: the level scripts' autosaves (`DisSeqAct_AutoSave`) go through (to
  the Autosave slot), so each mission's opening runs as in the original: Samuel's boat
  carries Corvo in (the player's matinee group rides the boat's bone; he steps off at the
  scene's drop area) while Samuel talks, and the objectives arrive after.
- **Choices**: the level scripts' choices (`DisSeqAct_DialogScriptedChoice`: going on to the
  next area or staying, "[I'll go to sleep now.]", "[Infect Bootleg Elixir]") are put to the
  player as the HUD movie's `PlayerChoice` menu draws them (`hud_playerChoice`: the options
  stacked up from the bottom left of the middle, each a `hud_plC_button` with its circle, the
  arc beside them; the highlighted one plays `over`), the screen letterboxed meanwhile (the
  choice state's `m_bUseLetterboxing`: `hud_blackStripes`). One with a title (`m_Title`,
  `m_bUseTitle`: Daud's "Your Orders?" over the last Overseers) has it left of the arc on its brush
  stroke (`_title_mc`), as `PlayerChoice.SetMenu` lays it out. As the movie's menu takes them on
  PC (`InputsManager`, `SelectionHandler`, as roshan's r614/blink research decoded them), Up
  and Down move a line (`Move`; `Stop` at the ends, no wrap) and Enter answers (`Validation`,
  the answer reaching the script 150 ms on); the pad's D-pad or stick and A do the same, and
  the A glyph shows on the highlighted option only while a pad is in use (`bUsingGamepad`).
  The mouse is the menu's too: the cursor comes free while a choice is up (back to the view
  once answered), entering an option's `btn` selects it (`Move`), letting go over it answers
  (`onRelease`). The number keys are the movie's dock bar, not the menu's. Walking away leaves
  them unanswered. Script: `choice A|B|C` (with `DH_CHOICE=show` to leave it up), `pointer X Y`
  (logical pixels; `pointer off`) and `click`.
- **Event messages**: the HUD tweak's game messages for runes and bone charms found
  ("2/3 Runes found", the first time "New Rune added / Press [J] to acquire Powers", "New
  Bone Charm added / Press [J] to equip") and mission clues ("Mission Clues updated / Press
  [J] to read"). The other lines are the original's own: a pickup's `m_CannotUseMessage` when
  he can carry no more ("You cannot carry any more elixirs", "... remedies", "You can't carry
  more ammo of this type"), a security panel's `m_UseMessage` once rewired ("This Wall of Light
  will now harm enemies instead of you.") or `m_CannotUseMessage` without a tool ("You don't
  have any rewiring tools."), a launcher's once disarmed, the Devouring Swarm's
  `m_CannotSpawnSwarmMessage`, the scripts'. The rewrite's own lines (kills, knockouts, parries,
  "Not enough mana", "Out of bullets", saves, deaths) are gone: the original says these with
  clips, sounds, the gauges, the saving icon and the death screen. Items a script hands Corvo
  go to the pickup log, as picked-up ones do.
- **Pickpocketing**: what a character carries (its spawner's `m_pStealablePickup`: a coin
  purse, a key) hangs at its belt; Corvo can take it from behind someone who hasn't noticed
  him, or from the body. Robbed while it stands, a character misses it a while later
  (`DisBehaviorStolen`, at its 100% occurrence; 3 to 5 s on, the brains' `m_fStolenMinDelay` /
  `m_fStolenMaxDelay`, where before it was 4 s every time): if nothing has set it on
  edge it stops and checks its pockets (the guards' `Empty_CheckPockets`) and says so
  (`ROBBED`: "Hey, I got snaked.", "How did I lose that? It was right here.").
- **Whale butchers' saws** (`saw.rs`; The Knife of Dunwall's `DLC06_Pwn_SawButcher`, holding
  `DLC06_Inv_SawButcher`, a `DisDLC06Tweaks_WepSaw`). Before, a saw butcher stood in a T-pose
  with his arms out whenever he fought, held no saw, and was named "Citizen".
  - A character's fighting clips now follow its weapon's `m_ItemPrefix`. The saw's is `Saw_`:
    `Saw_Idle`, `Saw_WalkN`, `Saw_RunN`, `Saw_Equip`, its short and medium cuts and its jump
    attack. Before, the swordsmen's `Sword_` clips were asked for, and the butcher's skeleton had
    none to play.
  - Its weapon is drawn as its own `m_pNPCSpecificTweaks.m_pEquippedMesh` (`DLC06_ButcherSaw`;
    the cleaver butchers' `DLC06_ButcherCleaver`, the assassins' sword), held on its
    `m_Sockets[1]` (the saw in his left hand, `SawWpn`) and put away on `m_Sockets[2]`. The saw
    attachment that is only an invisible stand-in for its traces (`m_bIsInvisible`) is no longer
    drawn. A weapon with animation sets of its own (`m_ItemAnimSets`) is skinned with them: the
    saw's chain and deflector run while he fights (`m_SawEquippedIdleAnim` `Saw_On`,
    `DLC06_ButcherSaw_as`) and stop otherwise (`Saw_Off`).
  - Running, the saw cuts Corvo before its blade (`DisDLC06Tweaks_NPCSawCut`, "Continuous
    Blade"): within `m_fSawDamageRadius` (2 m) of its `BladeEdge`, in a wedge
    `m_fSawDamageOriginWidth` (0.85 m) wide opening at `m_fSawDamageAngleDeg` (40 degrees),
    `m_SawDamagePerSecond` (5, 10, 20, 40 by difficulty), at most
    `m_MaxSawDamageApplicationsPerSecond` (20) times a second. It doesn't cut while he is
    staggered, down or spraying (`m_DamageDisabledStates`). A block doesn't stop it (our
    reading). It runs with its effect (`m_pSawEquippedPS`, `Butcher_Saw_Melee`) and its drone.
  - His spray of shrapnel (`DisDLC06Tweaks_NPCFireSaw`): 3 to 35 m off, within 10 degrees,
    every 8 to 11 s. He raises the saw (`Saw_RangeAttack_In`), sprays a shot every
    `m_FiringDelay` (0.05 to 0.1 s) for the loop (`m_fAbortMaxFiringDuration` 2.5 s at most),
    turning after Corvo, and lowers it (`_Out`). Each shot (`DLC06_Proj_SawProjectile`, 4 damage
    on normal) hits by his accuracy over its reach; its sparks (`m_pFireLoopPS`) fly at the
    muzzle and its trail flies to its mark, or past it to where it strikes. While he sprays, his
    combat behaviour's danger capsule (`DisDLC06Tweaks_AIBehavior_ButcherCombat`: 7.5 m long, 5 m
    wide) keeps the others out of its line.
  - His cuts meet no blade (`m_bDisableVersus`): no blade locks with a saw.
  - Butchers are named "Whale Butcher" in the logs and scripts.
- **Who can't be opened to a finisher or thrown off balance** (`DisDLC06Tweaks_VulnerabilityEx`,
  the pawn's `m_pDLC06SharedTweaks.m_pVulnerabilityExTweaks`: `m_VulnerabilitySetup` by
  `eDisVulnerabilityType`, Killable and OffBalance). The saw butchers and Corvo in Daud's last
  fight (`DLC07_Pwn_Corvo_*`) support neither. Parried or broken in a sword lock, they reel, but
  the next blow is an ordinary one, not a finisher, and they can't be choked mid-fight. Before,
  any character left reeling died to the next blow. Script: `stun S [NAME]` staggers the nearest
  character S seconds, as a parry does.
- **Light-mapped surfaces whose material has no light-mapped shader** (`level.rs`). Some
  materials' shader maps were cooked without a light-map program (`TLightMapPolicy`
  `FDirectionalLightMapTexturePolicy`): the blockout's unlit black and white
  (`Env_Blockout.Colors_unlit.black_unlit_INST`, `white_unlit_INST`: the Hound Pits' and the
  Flooded District's dark openings, a Trials map's walls), the Lighthouse's far and near water
  (`island_water_near.Water_Island_*_Inst`), a hat (`FemaleMiddle01Hat_inst`) and the rune
  recipe (`RuneRecipe_01_INST`). Before, those surfaces fell back to a plain lit material. Now,
  as UE3 takes the policy a shader map has, they are drawn with its program without a light
  map (`FNoLightMapPolicy`), their original shader. A sweep of every map's surfaces
  (`DH_FALLBACK_LOG`: each surface drawn without its original shader, by material and actor)
  found 41 of them in 11 maps.
- **The Brigmore Witches' river krusts drawn twice** (`dhcook`). Their actors are a subclass
  (`DisDLC07RiverKrust`), which the cook did not recognise as a krust when it skipped the
  game-animated shells' mesh components. Each Draper's Ward sewer and Brigmore estate krust
  also left a frozen copy of its shell in the level, open, which stayed on the wall after the
  krust was killed or moved. The cook now skips the components of these classes' subclasses
  too (the krusts', the fish's, the tripwires' and the launchers').
- **Mesh sections without a material** (`dhcook`). 168 surfaces in 29 maps (the Overseers'
  office dividers' backs, `over_int_divider_01`'s second section; others in the Distillery
  District, the Golden Cat, the Flooded District, the Knife of Dunwall's maps) have no material
  set. They were drawn in a flat grey of our own. UE3 draws such a section with the engine's
  default material (`GEngine->DefaultMaterial`, `EngineMaterials.DefaultMaterial`), and so
  do we now: its own shader map, with its `DefaultDiffuse` and `DefaultNormal`.
  - Checked: the sweep of every map now finds no surface drawn without its original shader.
- **The story packs' own front ends** (`dlcmenu.rs`, `menu.rs`'s `DLC_PACKS`). Before, The
  Knife of Dunwall and The Brigmore Witches were only lines on the main menu's Downloadable
  Content page that started their first map. Their saves were mixed with Corvo's, and leaving
  a mission or finishing the story went back to the game's menu.
  - Each pack now opens on its own menu map (`DLC06_Dishonored_MainMenu`, `L_DLC07_MainMenu`:
    what its whole-game package starts, `DisDLC06GameInfo.m_DLC06MainMenuCommand`). The menu
    tells the map what it shows as its movie does, by `fscommand`: the map's
    `GFxEvent_FSCommand` events are now cooked and fired (`OpenMainMenuScreen` brings the camera
    in, with its music).
  - Its home is its own movie's (`UI_MainMenu_DLC06.MainMenu`, `_DLC07`, cooked as
    `MainMenu_DLC06` and `_DLC07`): `MM_Home_Screen` with its blades, circles and texture, the
    pack's logo on its brush and Daud's portrait. The menu `MM_Home_Menu_item`s run down from
    the turned menu's top, 5 apart, and the chosen one moves 30 along and plays its `over`.
  - Its items, in its movie's own order (`SetHomeMenu`): Continue (its own saves only), New
    Game, Missions, Load (its own saves only), Credits (its menu tweak's `m_TrailerName`,
    `CreditsDLC06` / `CreditsDLC07`) and Back to Main Menu (`t_BackToMainMenu`). Before, Load
    came before Missions and an Options entry the packs' homes don't have stood among them.
  - Its new game uses its own difficulties' names and words (`t_difficulty<n>_DLC06`: Novice,
    Veteran, Elite, Master Assassin). Master Assassin stays locked, showing
    `t_LastDifficultyUnlockCondition`, until its campaign is finished; that is kept in the
    user's settings (`ProfileSaveWarning`). The new game warning names the pack
    (`t_Q_NewGame_DLC07`).
  - Its new game is its movie's `MM_NewGame_Screen`: the brush across the bottom with a dot for
    each difficulty (`MM_NewGame_Menu_item`, the chosen one turning and grown), and the arrows
    either side (`_arrL_mc`, `_arrR_mc`). Left and right, the arrows or the dots choose. Going in
    tells the map `ToNewGameScreen<n>`, each choice `SetDifficultyCameraAngle<n>` (the camera
    flies to Daud's figure for that difficulty, which appears in its smoke), and going out
    `FromNewGameScreen<n>`. The saves' screen tells it `ToLoadScreen` and `FromLoadScreen`.
  - The difficulty's name and words are on the card standing in the scene by Daud
    (`DiificultyUI_RenderMat`). As the menu's `DisGFxActionOpenMovie` does with its
    `RenderTexture`, the pack's `DifficultyInfos` movie (`DI_Infos`) is drawn into the map's render
    target (`DLC06_MainMenu_MS.DifficultyUI_RenderText`, 1024x512).
  - Before, the camera flew to the new game's view and straight back to the menu's. The menu
    played its way in with every event key, including `ShouldPlayMainMenu`, whose track fires
    only playing backwards (`bFireEventsWhenForwards` false), and that restarted the menu's
    camera. Event tracks now keep their flags (`bFireEventsWhenForwards`, `_Backwards`,
    `_JumpingForwards`): a scene played fires only the tracks that fire its way, and a skipped
    one only those that fire when jumped over.
  - Its scripts set its sound's place (`SeqAct_AkSetState`: both packs' menus put the Rothwild
    slaughterhouse's dockside, `State_DLC06_LVL_SlaughterExt_Dock_01`, for the ambience they
    play). Before, the scripts' Wwise states were ignored (the only op of all the maps' scripts
    the rewrite did not run), and the ambience played its default variant.
  - Its own missions (`t_Missions`, its movie's `m_missions`; the map's camera to its missions
    view, `ToMissionsScreen` / `FromMissionsScreen`): The Knife of Dunwall's three and The
    Brigmore Witches' four, as the game numbers them (`m_MissionImages` 12-14, 16-19), each
    with its picture (`UI_Mission_Large_DLC06`, `_DLC07`) and its name (`m_MissionNames`: "A
    Captain of Industry"...), played again from its start's save. Their statistics are kept
    by the same numbers.
  - Before, a story pack's mission starts and autosaves were written to Corvo's own slots
    (`m_MissionNumber` 0-3 being the packs' own count): starting The Knife of Dunwall's first
    mission replaced the Prison's start save, and a pack's autosaves took turns with Corvo's.
    Its missions' statistics replaced Corvo's first missions' records too. Each campaign now
    keeps its own two autosaves and nine mission starts. Its saves are named by their
    missions (`m_MissionNames`) rather than their maps, and its loading screens and save cards
    show its missions' pictures.
  - In its missions the pause menu offers `t_BackToDLC06MainMenu` ("Exit the Mission", to its
    own front end) and `t_ExitDLC06` (out of the pack), each asked first with the pack's name
    put in (`§DLC06_NAME§`). Its story's end goes back to its own front end.
  - The Knife of Dunwall's end is now kept by its chaos, low and high apart
    (`m_bDLC06ToDLC07HighChaosFound`, `_LowChaosFound`). Before, a second ending overwrote the
    first. The Brigmore Witches' new game, with an end found, asks which progression to take up
    (`MM_TransitionFromDLC06_Screen`: `t_transitionFromDLC06Desc`, Low Chaos, High Chaos, or
    `t_noDLC06Save`), asking to be sure (`t_useDLC06Save_q`, `t_useNoDLC06Save_q`). Its scripts'
    `DisDLC07SeqAct_ImportTransitionPlayerData` then takes up that one, or none.
- **The Knife of Dunwall's and The Brigmore Witches' sounds and voices** (`dhcook::audio`,
  `AUDIO_DLC`). Before, the audio cook took only the Dunwall City Trials' banks and seven of
  Daud's kit's. In the two Daud campaigns, every line the DLC added was silent, with only its
  subtitle: the Brigmore Witches' Dead Eels' ship had sound for 940 of its 1931 lines. So were
  the butchers' saws, the witches, the acid bottles and the rest of the DLC's world.
  - The cook now takes every package of DLC06 and DLC07: their 52 and 135 sound packages and
    their English voice packages (`Bk_*.INT`, 176 and 214).
  - The game's own banks still come first. An event or a medium the DLC ship again (DLC07
    carries DLC06's banks too) keeps the first one read.
  - Checked: every line of the Dead Eels' ship, Brigmore Manor and the Tower's DLC map now has
    its sound.
- **The Dead Eels' acid bottles** (`gadgets.rs`; The Brigmore Witches' `DLC07_Inv_Grenade_Thug`,
  throwing `DLC07_Proj_AcidBottle`). Before, the Dead Eels, Lizzy Stride and Edgar Wakefield
  threw an overseer's grenade: its mesh, one blast of 30 damage and the grenade's fireball.
  - A character's grenade now flies as its projectile's own mesh
    (`m_pGrenadeTweaks.m_pSkeletalMesh`: the acid bottle is `DLC07_KrustSpitBottle`; the
    overseers' stays `Grenade`), with its trail (`m_pTrailEffect`, `DLC07_AcidBottle_Trail`).
  - A blast that lingers (`DisDLC06Tweaks_Explosion`, the class Daud's chokedust uses) leaves
    its cloud for `m_fExplosionDuration` (3 s). Every `m_fDamageInterval` (0.33 s) it catches
    the characters within `m_fDamageRadius` (3 m) and Corvo within `m_fPlayerDamageRadius`
    (4 m), in sight of it. Each is caught once (the explosion's `m_DamagedActors`: our reading),
    for `m_RadialDamage` (30). Corvo caught sees its lens effect (`m_pCameraEffectTweaks`,
    `DLC07_CamEffect_AcidBottle_AOE`: the green haze).
  - It plays its own effect and sound (`DLC07_AcidBottle_Explosion`,
    `Snd_AI_Thug_Proj_Acid_Expl`), kills the rats within `m_fRatKillRadius` (4 m), is heard as
    far as `m_AINoiseLoudness` (`EAINoiseLoudness2`), and keeps its danger zone up
    `m_fAdditionalDangerTime` (5 s) longer. Saves keep a bottle in flight as a bottle.
  - A character caught in it coughs where it stands, as its damage type has it
    (`DisDLC07DamageType_DeadEelsBottleExplosion`'s `eDisPawnHitReactionType_DLC07_Cough`: the
    DLC's anim definitions play `DisDLC07NPCAnim_Coughing` as `Generic_SmokeBomb_In`, `_Loop`
    and `_Out` once through, their own sounds with them, `Civ_Weeper_Cough_Male_Short`). It isn't
    knocked down, and a death in it is no one's (`m_bInstigatorGetsBlame` false).
  - Script: `lob [NAME]` makes the nearest character with grenades lob its own at Corvo;
    `DH_GADGET_LOG` logs what each grenade strikes.
- **Blasts under water** (`DisTweaks_Explosion`, `Twk_ExplosionBase`): a grenade gone off in the
  water bursts at its surface, `m_pBelowWaterSurfaceEffect` (`Ps_Grenade_Surfwater_Expl`: a
  column of spray and foam) over it while it's within `m_fMaxDistanceBelowWaterSurface` (15 m)
  of the surface (our reading of the depth's use), and sounds muffled
  (`m_pBelowWaterSurfaceSound`, `Snd_Grenade_Expl_Underwater`). Before, it burst in a fireball
  under the water with the open-air blast. A grenade there has a blast of its own
  (`m_pUnderwaterExplosionTweaks`): 5 m wide, in full to 1.5 m, 25 damage, with
  `Ps_Grenade_UndWater_Expl` where it goes off.
- **A blast is heard as one** (`m_AINoiseLoudness`, 0x00A0A4A8, decoded for this rewrite): a danger to
  all within 60 m (`EAINoiseLoudness4`), 30 m for a whiskey bottle's or one under water. Before, every
  blast was a passing threat to those within 25 m.
- **Characters warn Corvo before turning on him for a blow** (the brain's `m_pReactionTweaks`,
  `DisTweaks_AIBrain_Reaction`: `m_Response_HurtByPlayerAlly` for one of his side,
  `m_Response_HurtByPlayerNeutral` for the others; each `TweakAIResponse`'s fields over the class
  default's). Before, any fighter he struck, and any neutral he hurt, turned on him at once,
  and his allies never did.
  - A struck character first gives its `m_iNumWarningsBeforeReaction` warnings, each with its
    `m_WarningDialogHook` line (`NOTICE_ALLY_BETRAYAL_WARNING`: Havelock's "Stop at once!",
    Samuel's "Come to your senses, man!"). Warnings are forgotten `m_fWarnDuration` after the
    last where `m_bWarningsExpire`.
  - Then it answers: its `m_ReactionDialogHook` line, and, for `ResponseCategory_Hostile`, it
    takes him for an enemy. A `ResponseCategory_Harmless` answer stays a line (Griff, Granny
    Rags, Emily, the Overseers' Martin).
  - Most allies warn once and forget it in 10 s. The Hound Pits' people, Havelock and Emily
    forget it in a tenth of a second, so they never turn. Neutrals turn at the first blow (no
    warnings), except the whiskey thugs and the bridge's, who warn once.
  - A blow counts at `m_fResponseThreshold` (1) damage or more; one at someone who can fight
    counts whatever it does (our reading). Script: `strike D [NAME]` deals a sword blow of D.
  - Those who see him pickpocket someone answer with `m_Response_WitnessPickpocket`. Most only
    mutter (`NOTICE_SUSPICIOUS_ACTIVITY`, harmless). Lady Boyle's party guards
    (`BrainTweaks_Guard_Elite_Party`, `_ShawGuard`) warn him once, and seen at it again within a
    minute, turn on him (`COMBAT_BLIND_ATTACK`). Before, no one minded. Script: `faceme [NAME]`
    turns a character to face Corvo.
  - The harmless responses (`ResponseCategory_Harmless`) now play too: one who isn't his enemy,
    within 15 m, hearing his shot or his blade ring (`m_Response_PlayerThreats`) answers with
    `NOTICE_THREATENING_ACTIVITY` (Boyle's party guards' "Now what?", Havelock's "What in the blazes
    was that?"); a thing breaking while it watches him (`m_Response_Breakable_Broke`),
    `NOTICE_SUSPICIOUS_ACTIVITY` ("Corvo? What are you up to?"). It is taken aback by it (but in a
    scene of its own, or a story character), once in 10 s at most (our reading). Before, his friends
    and the neutrals took no notice; a voice without the line stays quiet, as the original's would.
- **Hound masters whistle for their wolfhounds** (`aiworld::summon_hounds`, the brain's
  `DisTweaks_AIBehavior_SummonWolfhound`). Before, overseers fought alone, and the backyard's
  kennel hounds came only when another hound called for help.
  - Fighting Corvo and knowing where he is, a hound master whistles (`m_SFX_Whistle`,
    `Snd_AI_Overseer_Dog_Whistle`, heard as far as its `m_SummonLoudness`). Up to
    `m_iMaxHoundsToSummon` wolfhounds then come at him, again every `m_fSummonInterval` (30 s)
    while it fights.
  - It calls its own squad's hounds, or any squad's without `m_bSquadTagMustMatch`. The
    Overseer office's backyard masters use `TweaksBehavior_SummonWH_InterSquad`: three hounds,
    any squad, so they bring the barracks' and the yard's. The office's and the kennel's own
    masters call only their squad's, which has none.
  - Hounds standing about come first, nearest first. Then come the kennels' hounds that wait for
    a call (`m_bSpawnOnHearHelpRequest`), spawned as reinforcements are and sent at him.
  - Our readings, since the original's pack process isn't decoded: the whistle's 50 m reach, and
    sleeping hounds staying asleep.
- **A character carries what its loadout holds, even nothing** (`m_ContentInventoryLoadout`).
  Before, a type whose loadout was empty was armed by its kind's guess: the weeping thugs of the
  Distillery District and the Flooded District, Coldridge's prisoners in their cells, and the
  trials' chain-kill targets drew swords they don't have. A type with no cooked stats still
  falls back on its kind. Script: `DH_CLIP_CENSUS=1` logs each type's resolved stance clips
  (prefix, idle, walk, fighting stance, run, blows, draw), to find any left without them.
- **River krusts**: the Flooded District's shellfish (`DisRiverKrust`) play their tweak's
  states (`m_AnimSequences`): shut in the shell, opening when someone comes within range and
  in sight, spitting volleys of acid that arc and lead a moving target (damage by
  difficulty, the trail and splash effects), clamping shut when Corvo comes close or strikes
  the shell. Damage goes through the original's filters: blades and bolts glance off a shut
  shell, bullets barely scratch it, explosions kill it; open, one hit does. A dead krust's
  pearl can be taken (25 or 50 coins). The level scripts' volleys at their targets
  (`DisSeqAct_RiverKrustSpitAtTarget`) play too.
- **Hagfish**: the fish (`DisFish`) roam the water around their place; a swimmer near them is
  set upon and bitten (`m_DamagePerHit` by difficulty, at most every `m_fMinTimeBetweenBites`),
  bodies in the water are eaten, in clouds of blood (their eating clip's
  `DisNotify_PlayRatBiteEffect`, `Underwater_Blood_01` from the mouth; before, none showed), and a
  blade, bolt, bullet or blast kills one, with the blade's
  flesh sound (`Snd_Imp_Sword_on_Body_cue_ak`; before, a name no bank holds, so it died
  silently). (A thrown grenade's whoosh is its throw clip's own, `Gadgets_Grenade_Deploy`'s
  `Snd_P_Bash_Light_cue_ak`; the `Snd_Grenade_Throw` the throws also posted is no event of the
  game's and is gone.)
- **Daud's assassins** fight with their left hand's gifts (`Twk_Inv_AssassinHand`): they
  teleport in a swirl to 3-8 m of Corvo (`DisTweaks_NPCTeleportSpell`), drag him towards them
  from afar (`DisTweaks_NPCAttractSpell`, 8-30 m, 4-8 s; a blink breaks free), holding their
  blades till he arrives for the coup de grace (`DisTweaks_NPCAttractSpellCoupDeGrace`: a big
  slash within 2.7 m, from any angle, that no sword lock can catch: its `m_bDisableVersus`), and shoot their wrist bows (`DisTweaks_NPCFireBow`,
  damage by difficulty).
  - While the spell holds him his view takes its grade (`m_AttractPpOverride`: two stops darker, a
    green cast in the shadows and middle tones, gamma 0.9), blending in and out at
    `m_fAttractPpOverrideBlendSpeed` (2 a second). The cooker reads the struct down the tweak's lineage
    (the class's default, `Twk_Inv_AssassinHand`, Daud's hand, the level's), as each sets only part
    of it. Before, the view stayed as it was. Script `whalerpull S` makes the nearest whaler pull.
  - The spell has its clips: the hand raised (`Sword_Power_Attract_In`), held while he comes
    (`_Loop`), standing for it. Then the coup de grace (`_Attack`, carried at him as far as the clip
    steps), or the spell let go (`_Cancel`). Their sounds play at the clips' cues.
  - A wrist bow shot is a clip of its own (`Sword_RangedAttack`), standing for it. The bolt leaves
    at the clip's cue (0.73 s), hitting as the bow's accuracy has it then.
  - Their dodges step with their own clips: `Sword_SideStepLeft_DodgeIn`, `_Right_`, and
    `Sword_BackStep` (3 m, like their `m_fBackStepDistance`). A dodge to the side ends in a
    slash out of it (`_DodgeAttack_Small`): the next blow, if it comes straight out of the dodge,
    or else one of its own with Corvo still in reach. Their set has no way out of the dodge
    without it (`DodgeLeftOut`), so we read it as every time.
- **Delilah's witches** (The Brigmore Witches, `DLC07_Pwn_Witch_*`) fight with their hand's
  spells beside their blades. Their hand (`DisDLC06Tweaks_WepWitchHand`, each kind's
  `DLC07_Inv_WitchHand*`) is cooked as `NpcWitch`, with its contexts' ranges, angles, cooldowns
  and damage. Before, they were named "Citizen" and only fought with their blades.
  - The scream (`DisDLC06Tweaks_NPCWitchScream`, `Sword_Attack_Scream`): Daud within 4 m and
    60 degrees before her. It strikes along her line as far as 5 m, within its radius of it, at
    the clip's `DisDLC07Notify_WitchScreamDamage` (0.55 s). It is a strong blow that can't be
    blocked (`DisDLC06DamageType_WitchScream`), 10/15/30/50 by difficulty.
  - Her magic (`DisTweaks_NPCFireBow`, `Sword_Power_RangedAttack`): four bolts of
    `DLC07_Proj_WitchMagic`, loosed at the clip's four `DishonoredNotify_FireProjectile`s. They
    fly at 15 m/s, invisible but for their trail (`Witch_Missile_Trail`), and fall a little
    (`m_fGravityMultiplier` 0.18). Each strikes the world or Daud for the hand's ranged damage.
  - Her vanishing (`DisDLC06Tweaks_NPCWitchTeleport`): gone in her effect for
    `m_ReappearanceDelay`, her body and hat hidden, then back where Daud is in sight. She comes
    back as far from him as the context says and within its angle of where she was, or nearer him
    from any side if no place is found.
  - A tentacle called up (`DisDLC07Tweaks_NPCSummonTentacle`, `Sword_Power_SummonTentacle`):
    only where one of the level's tentacle spots is free within 7 m of Daud and 35 m of her.
  - Our reading where the data is silent: the scream comes on half its turns; a vanish within
    her ideal reach and in his sight is rolled once at 25%.
  - A hidden character's hat and other worn pieces are hidden with it now: its joints carry
    their own visibility. Before, a hidden character's hat stayed floating where it was.
- **The witches' tentacles** (`DLC07_Pwn_Tentacle_*`) rise at the level's tentacle spots
  (`DisDLC07TentacleSpawner`), as their attack substate has them
  (`DisDLC07Tweaks_AISubState_TentacleAttack`):
  - Rising (`Tentacle_PopOut_01`, `DLC07_Tentacle_Spawn_In`) by its root, which hangs 2 m under
    its pawn (`Origin` 200). The cooker now keeps the root's motion for its clips, as it does
    for the carried bodies'. Before that, the clips left it under the floor.
  - The ground about it burns (`m_fAOERadius` 4 m, `m_AOEDamage` 1/1/2/4 every 0.2 s, its dark
    `DLC07_Tentacle_AOE`).
  - From 3-12 m and in sight it draws Daud in (`Tentacle_Pull_*`, every 2-4 s, letting go 2 s
    after losing him). The draw's speed (2-6 m/s) is our reading.
  - Within 5 m it winds up (0.8 s) and seizes his arm (`Tentacle_GrabArm_*`; his
    `Ply_ArmGrab_In`, `_Loop`, `_Out`, from `DLC07_PlyDaud_Tentacle_as`). The scripts are told
    (`DisDLC07SeqEvent_GrabbedByTentacle`: Delilah's lines in the void). He breaks free with his
    blade: 1/2/3/4 presses by difficulty, from `DisDLC07Tweaks_NPCTentacleGrab`'s loop settings,
    with the class default for the one it leaves unset.
  - Blades and bolts hurt it (25 health, its `NoneTentacle_Hit*` flinch).
  - Dead, after 8 s without a hold on him, or with its witch fallen, it sinks
    (`Tentacle_DeSpawn`). A death tells its spot's `SeqEvent_Death` to the scripts (the void's
    Delilah counts her briars).
  - Script: `tentacle [REACH]` calls one up by Corvo; `alert [NAME]` sets nearby characters
    fighting.
- **Delilah's grave hounds** (`DLC07_Pwn_Gravehound`) are bones that won't stay down, as their
  pawn tweak has them (`DisDLC07Tweaks_Gravehound`, cooked as `NpcGravehound`). They fight as
  the wolfhounds they are built on. Before, they died like any hound and stayed dead, and the
  ones meant to lie as skulls stood up at the level's start.
  - Alive, smoke trails from their spine and shoulders (`m_AliveLoopingEffects`:
    `DLC07_Gravehound_Idle_A/B/C`).
  - Killed, they fall apart (`m_DeathEffects`, the body gone over `m_fFadeOutDuration` 0.85 s)
    and drop their skull (`m_pSkull`, `DLC07_Twk_Gravehound_Skull_V2`'s mesh, 0.75 s after,
    smoking: `DLC07_Skull_Idle`).
  - While the skull lasts, the hound gets up again after 3.75-4.25 s (`m_RespawnTime`,
    `Generic_Respawn_In`, `m_RespawnEffects`, `Gravehound_Respawn`), hunting Daud if it was. It
    rises where the skull lies, or up to 10 m away on the navigation mesh when he stands within
    5 m (`m_fRespawnLocationSearchRadius`, `m_fRespawnLocationAvoidPlayerRadius`). There is no
    limit (`m_RespawnCountLimit` -1).
  - The skull's 5 health (`m_Health`) broken by a blade, bolt, bullet or blast
    (`DLC07_Skull_Destroy`, `Gravehound_Skull_Impact`), the hound is gone for good. Saves keep
    that.
  - Those whose spawner says `m_bStartAsSkull` lie as their skull from the start. They get up
    (after 0.7-0.8 s, `m_StartAsSkullDisturbedSpawnTime`) when the scripts call them (the
    manor's sleeping hounds waking one after another), when their skull is struck, or, with
    their `m_SpawnAtSuspicionLevel` set, when someone within 30 m is alerted (the 30 m is our
    reading).
- **The stories' last script hooks**, each of which did nothing before:
  - `SeqAct_Trace` asks the world, next frame, whether its walls and props stand between two
    things (not the characters, as `bTraceWorld`). It gives the distance and "Obstructed" or
    "Not Obstructed": the void's Delilah breaks off her ritual once Daud has her in sight.
  - `DisDLC06SeqAct_DestroyArcMines` clears Daud's placed mines from its volumes before a
    scene plays there (Timsh's streets, the ship's deck, the void).
  - `DisSeqEvent_WitnessedInteraction` fires when something is used in someone's sight
    (Coldridge's guards turn on Daud seen at the cell levers).
  - `DisDLC06SeqEvent_DropAssassinate` fires on a kill from above, and
    `DisDLC06SeqEvent_Landed` when he is back on the ground (the hideout's "Message from the
    Empress").
  - `SeqAct_GetVelocity` reads 0: its one use, the mill's, feeds a debug log.
- **Script-made pickups**: the level scripts' actor factories (`SeqAct_ActorFactory` + `DisActorFactoryTweakObj`) make runes, bone charms, coin pouches, elixirs and notes at their spawn points (the Hound Pits' tutorial rune, the Hub's rewards); each is cooked as a pickup with a hidden instance of its mesh that the script's spawn moves into place. Pickup names standing for their item ("`i", "`k") show the item's name.
- **Whale oil tanks** (`DisWhaleOilBattery` + `DisTweaks_WhaleOilBattery`): physics props seated in their receptacles; picked up, carried and thrown like any prop, they burst on a hard knock or a blow (their break step's `m_pExplosion`: 8 m, 50 damage), and a receptacle runs its device only while a tank sits in its seat. Holding a tank at an empty receptacle: "[F] Insert Whale Oil Tank". Explosions reach only what they can see.
- **Cinematic mode** (`SeqAct_ToggleCinematicMode`): the picture goes between the HUD movie's two
  black stripes (`blackStripes_mc`: 70 stage units at the top and the bottom, each out to the
  window's edge, coming and going over a quarter of a second, `Strong.easeOut`) unless the op says
  not to (`m_bHideLetterbox`, 49 of the 387), and all of the HUD but the subtitles and the choices is
  gone whatever `bHideHUD` says: the mode shows and hides by the HUD's own mask
  (`eDisHUDMaskLevel_Cinematic`), as roshan's r614/blink research decoded it. What it keeps from
  Corvo is each its own: walking (`bDisableMovement`), looking (`bDisableTurning`), his buttons
  (`bDisableInput`; holding Use to skip and the quick save still work), his arms (`bHidePlayer`).
  Released after four minutes at most should a script never let go. Before, there were no stripes in
  the boats, the arrest or the duel, 84 kept the HUD up, looking was never held (216 hold it), and
  one that held only his buttons held nothing.
  A map change's own scripts (`Changelevel_FadeIn`, which ends the mode) now run ahead of the new
  level's, being the persistent level's: Coldridge's interrogation and the boats begin in the mode
  and stay in it. Before, they ended it as it began.
- **The level's grade by its override flags**: a field of the level's settings
  (`WorldInfo.m_ArkDefaultPpSettings`, an `ArkUberPpParameters`) counts when its group's and its
  own override flags are set, each at the struct's default where the settings leave it (on, but
  for the post-desaturation, grain, brightness and contrast), as the scripts' and the powers'
  gradings already did. Before, the cook took every value: Eminent Domain's estate
  (`DLC06_Timsh_Estate_P`), whose settings hold 100 % post-desaturation and a far blur from 0 m
  (values its flags must leave off: our reading, the original's estate being in colour and
  sharp), was drawn grey and blurred throughout. Maps cooked before keep their values but drop
  the post-desaturation and a depth of field focused nowhere; `dhtool patch-post DIR` takes a
  cooked map's grade again from its persistent level's package. The levels' own flags bear the
  defaults out: Daud's base, the Brigmore Witches' opening, Kingsparrow and the Tower's yard
  turn the depth of field's override off (`m_bOverrideDOFParameters`) over far blurs (70 % from
  3.5 m in the opening, all of it past 20 m in the base and the yard), which they drew before;
  the slaughterhouse's streets leave their contrast unflagged, Kingsparrow its highlights.
- **The scripts' clock in bent time** (`kismet.rs` `tick_dilated`): the level scripts' delays (`SeqAct_Delay`), timed ops, links' delays and playing matinees go at the world's pace, so Bend Time slows them and its second level stops them, and the wheel and slow motion slow them too; an op marked `m_bAlwaysOutOfBendTime` (a link's delay: the op it leads to) goes on at Corvo's own pace, as roshan's r614/blink research decoded the sequence's tick (0x00700740: the flagged ops' time is the player's, the others' the world's). The Outsider's scripted slowing in Daud's base, whose delays are all marked, plays out at his pace, while a scene's timed steps hold for the stopped world. Before, every script ran in real time through bent time: a scene's characters went on acting it out while the world around them stood still.
- **Attachments** (`SeqAct_AttachToActor`): emitters ride the character or prop they're attached to; triggers attached to a character move with it, touch volumes and now lines of sight (`SeqEvent_LOS`) too, kept as far from the character as when attached. Before, a line of sight stayed where the level put it: Edgar Wakefield, whose sighting on the Undine opens The Brigmore Witches' way, could be looked at and never found once he had walked off.
- **Level-script AI**: noises (`DisSeqAct_AINoise`, by loudness and context), distractions, suspicion, searches, guarding a place, scripted Whaler teleports, clearing and psychic attention, following someone, scripted shots (`DisSeqAct_AIShoot`: shots, accuracy), level swarms sent somewhere (`DisSeqAct_SetRatSwarmCustomBehavior`); an actor factory's "Spawned" is its spawn point (a PA speaker's announcements play from there); security circuitry panels ("[F] Rewire", with a Rewire Tool) rewire the nearest device of their kind. Brain flags (`DisSeqAct_AISetBrainFlags`, enabled, disabled or toggled: no attacking, no melee, no shooting, civilians who won't panic) hold the Flooded District assassins and others back; `DisSeqEvent_PlayerHeard` fires as a character hears Corvo, `DisSeqEvent_RatPossess` as he goes into a rat and out; `DisSeqAct_BodyShadowKill` marks characters whose bodies turn to ash as they die (Daud's Whalers).
- **Usable objects** (`DishonoredUsableObject` + `DisTweaks_UsableObject`, 626 across the maps: lockers, bins, chests, trunks, hatches, sewer plates, switches, crank wheels, valves, safes and their dials, security panels): the moving part is cooked as an animated type (its skeletal mesh and the tweak's anim sets, following the tweak's named fallback chain) and replaces its bind pose in the level; each use moves it into its next stage (`m_Stages`: the stage's sequence and sounds, its prompt override, `m_bDeactivateUsableWhenDone`) and raises its `DisSeqEvent_Used` on that stage's own output (a hatch's "Close" stage fires "Close"; tried while locked, "Used But Locked"). The valves and crank wheels are held to use, as the original's (`m_bHoldToUse`, `m_HoldToUseData`, decoded from the user's Dishonored.exe for this rewrite): held [Use] turns the wheel over its `m_fTimeToFullyUse` (its sequence, and the gate or bridge it drives, `m_pRemoteActorToDrive` with its `m_RemoteActorAnimName`, set to the hold's progress, its loop, stop and complete sounds and the driven actor's, the HUD's interaction gauge in blue), "Started Holding" on each press and "Stopped Holding" as it's let go, or after the stage's output once it's turned all the way; let go before then, it runs back over its `m_fTimeToFullyRewind` where it rewinds (`m_bAutoRewind`), else stays; one that never completes (`m_bNeverCompleteStage`) waits at its end. `DisSeqAct_ActivateUsable` moves it stage by stage until its next use is the op's `m_TargetStageIndex` (-1, the class's, for one stage on; one already there is left unless `m_bForceAdvance` takes it round), each move playing its stage after the last and raising its `DisSeqEvent_Used` output, as roshan's r614/blink research decoded the op (0x00b9aae0 / 0x00b9ac90) and the event (0x00a57640). Before, the goal was read as a variable link, which no op has, so every one moved its usable a single stage on, and untold: Coldridge's cell control system, whose lever's pull sends its three dials back to 0 (each turning on to its "9" or "D" stage, whose output sets its reading back to 0), left them a notch on instead with their readings as they were, so the cell dialled up was not the one the lever opened (75 of the maps' 213 such ops set a goal: Galvani's safe dials, the Hound Pits' and streets' doors and levers). Of several usables in reach, the one nearest the crosshair is used (the least off the view's line, the nearer of those as close), as the original's use trace finds what it is aimed at; before, the one nearest the eye, and of the cell control's dials and lever, all within a metre, the lever could not be had. Kept in saves. Script: `usable [LABEL|#INDEX] [D]`.
- **Paths**: characters walk the original navigation meshes (each level's `DisPylon` `NavigationMeshBase`, version 28: vertices, the edge storage table, polygons, then `FNavMeshEdgeBase` / `FNavMeshPathObjectEdge` records in the table's order), cooked into `scene.navmesh`: A* over the polygons through their shared edges, then the funnel through those edges (kept clear of their ends) for the corners; 12 searches a frame, again when the goal moves. They open the unlocked doors in their way (within `m_fNPCClosenessToOpen`, 2 m) and close them behind them once through, no one within 4 m and Corvo farther (`m_fNPCClosenessToNotClose`, `m_fPlayerClosenessToNotClose`), unless he or a script opened them, as roshan's r614/blink research read the door's tick. `census` reports how many walk paths.
- **Those the story can't go on without** (`plot.rs`: `DisTweaks_NPCPlotSettings`, their type's
  `m_pPlotSettingsTweak`). The loyalists and servants at the Hound Pits, Samuel at his boat,
  Martin in the pillory, Emily at the Golden Cat, the Empress and her court in the prologue, Billie
  Lurk: one dead (`m_GameOverWhenDead`), turned on Corvo by what he did to it or choked out by him
  (`m_GameOverWhenHostileToPlayer`), struck by a sleep dart or bitten by his rats
  (`m_DamageTypesThatCauseGameOver`), or with him in its body
  (`m_GameOverWhenPossessedByPlayer`) ends the game `m_fDelay` (2 or 3 s) later with its words:
  "The Loyalist Conspiracy is dissolved". Not one the scripts kill or set against him themselves
  (the Empress, Billie Lurk's fight: our reading). Before, nobody minded: Corvo could cut down
  Admiral Havelock at his own bar and go on. The scripts' own endings (`DisSeqAct_GameOver`) now wait
  their `m_fDelay` too (13 of the maps' 43, 1.5 to 3 s), so a victim is seen to fall
  first, and no save is taken meanwhile (`DIAT_GameOverPending`).
- **Spawners' limits**. A squad (`m_Squad`) has only so many standing at once and so many ever
  (`DishonoredMapInfo.m_SquadInfos`, `m_MaxNPCsAlive`, `m_MaxNPCsTotal`, 0 no end; 843 squads in the
  data): the original's spawn refuses past them (0x00A5E790, as roshan's r614/blink research found),
  at the level's start as later, and its bodies out cold or dead leave their place to another
  (our reading). `DisSeqAct_StartSpawn` tells "Spawned" as they come, "Failed" as one is refused and
  "Finished" when none is awaited, and so do the spawners' own `DisSeqEvent_Spawned` ("Failed"). The
  scripts chain their reinforcements on "Spawned" and try another spawner, or again later, on
  "Failed". Before, everyone asked for came: the slaughterhouse's alarm brought its yard's
  guards beside those still standing at their posts (a cap of one or two in each of seven squads),
  Kingsparrow's walls filled without end, and the Tower's yard began with four elite guards for
  its two. The op's `m_bSpawnEvenIfVisible` (false on 119, 90 of them Kingsparrow's) is heeded:
  none comes in Corvo's sight or within 10 m of him (`m_fPlayerMinRangeForSpawning`), refused
  after a second of it (our reading). A spawner's own delay between two
  (`m_fDelayBetweenSpawnsOverride`, 10 to 35 s: Timsh's estate, the Golden Cat) is waited out, and
  its bodies may be only out cold (`m_bTreatAsKnockedOut`: at the Hound Pits after the Flooded District).
  How many ever came is kept in saves. `dhtool patch-npcs DIR` gives cooked maps all of this.
- **What the scripts' ops are told, and by whom**: an op's inputs come by the variables linked to
  it or, where none is, from the op itself (`Vm::read_or_own`), older ops' links going by the
  property's own name. An audit of every link and property in the 71 maps against what the ops read
  (2,846 kinds) found these unread:
  - `DisSeqAct_DialogInputs`' one-shot dialogue set on the op (`m_pDialogOneShot`) or by an old link:
    21 ops were silent. Lord Shaw's duel in the Boyles' street is explained, counted down and
    judged; the Boyles' doorman says "Quite a costume" and lets Corvo in on his invitation; Captain
    Curnow tells of the High Overseer's death and fights his way out, Campbell shouts for his
    guards, and Overseer Martin thanks Corvo for the pillory.
  - `SeqCond_IsAlive`'s `Players`: whoever they were, they were alive. An Overseer's partner no
    longer goes on following a dead man after a possession ends, and the kennels' and Campbell's
    office's scripts tell who is left.
  - `DisSeqAct_AIRingAlarm` sends its characters, whoever they are, to suspect, and run to the bell
    nearest them and ring it (`ForceRingAlarm`, 0x00b3faf0, as roshan's r614/blink research decoded
    it), their attention where its enemy was last. Before, they fought Corvo from where they stood,
    knowing where he was.
  - `DisSeqAct_AIPsychicAttention`'s and `DisSeqAct_AIClearAttention`'s `Attention Target`: another
    than Corvo. Slackjaw, out of Granny Rags' pot, knows where she is and goes for her, as others do
    on Kaldwin's Bridge and in Daud's base. Before, they all knew where Corvo was instead. Attention
    cleared stays away for `m_fForHowLong` (9,999 s in Dunwall Tower).
  - `DisSeqAct_UberPostProcess`'s `m_fWeight`, a grade at part of its strength: Corvo's sickness at
    the Hound Pits comes on in fifteen steps from 0.4 of it to the whole. Before, the first wave was
    already the worst.
  - `SeqAct_CameraFade`'s `FadeColor` and `bPersistFade`: 82 fades are white, pale or blue, not
    black. The rats' tunnels under the Abbey, the Outsider's dream and Kingsparrow Island's scripts
    go by white, his shrines fade back from grey, and a fade not kept is gone at its end.
  - `DisSeqAct_MissionStatsTracking`'s "Chaos Level Threshold (End)": a mission's statistics call
    its chaos high from the level the next mission's high-chaos version starts at. Before, from the
    one the mission just played had started at, so a first bad mission was told "High" where its
    successor was the calm one.
  - `DisSeqAct_ActivateUsable` on a bell (Captain Curnow's, the Lord Regent's alarm rung by his own
    hand) or a tap (whoever washes there runs the water), `DisSeqAct_AIDoSimpleBehaviors`'
    `BehaviorTarget` (begging before Corvo or the one who has them), the old `Targets` links of
    `DisSeqAct_Lock` and `DisSeqAct_StartSpawn` (the refinery's Assassins), `DisSeqAct_AISetPatrol`'s
    `m_pStartActor`, `DisSeqAct_UpdateTaskTarget`'s `m_pTargetActor`, a message or a fade's time by
    variable, an abstract item's `m_Quantity`, and what Griff drops when struck in the Back Alley
    Brawl (a linked `m_pPickup`: elixirs, bullets, bolts, a spring razor; before, nothing).
  - What an op leaves unset, against each class's own defaults (`Default__DisSeqAct_...`):
    `DisSeqAct_AIShoot` shoots till told to stop, not once (Lord Shaw in his duel), and is heard of
    when it has done, or been kept from it, not after a time of ours; `DisSeqAct_AIClearAttention`
    lasts 10 s; rain starts with 15 drops a second on, not 40 at once; the trials' Dark Vision lasts
    15 s and their wave's banner 2; a view turned with no `m_fBlendTime` turns at once.
  - `DisSeqAct_PlayerTrackTarget` turns Corvo's view over its time and lets it go, or, with
    `m_bHoldUntilStopped`, keeps it within `m_fRotationFreedomYaw` and `_Pitch` of what it is on (45
    degrees about Daud as he gives in, 8 as Samuel takes Sokolov off, none where Corvo meets Piero).
    Before, all of them held it fast, for good where no stop followed.
  - `DisSeqAct_BendTime` comes and goes over `m_fTransitionDuration`, slows Corvo too
    (`m_fPlayerTimeDilation`: 0.375 as Daud gives in, 0.3 as the Empress is struck down) and
    looks like his own Bend Time where told to (`BTET_PlayerEffect`).
  - `DisSeqAct_CancelPlayerActivePower` ends the power it names (`m_pPowerClass`: 22 of the 68
    Possession, whose host is left), not Bend Time and Dark Vision whichever was meant.
  - `DisSeqAct_NPCTrackTarget` turns the character to face whom it follows (`m_UseFaceTo`), not its
    head alone; `DisSeqAct_NPCMarkForVanish` minds its `m_fRequiredDistance` and
    `m_bRespectSearchAndCombat`; `DisSeqAct_AINoise` has its own reach (`m_fCustomSoundRadius`, the
    ship's horn 1,500 m); `SeqAct_Teleport` leaves the facing be where told to (`bUpdateRotation`,
    171 of them); touch volumes leave out Corvo or his host while he possesses someone
    (`m_bIgnorePossessingPawn`, `m_bIgnorePossessedPawn`); a tutorial has the pad's own words
    (`m_TutorialMessage_Gamepad`) with one in hand.
- **What breaks off a scene** ("Interrupted", 564 of the maps' scenes with something wired to it).
  A scene is a behaviour of its characters' brains like any other, in the slot its priority gives
  it (`SeqAct_Interp`'s `m_AIBehaviorPriority`, unset for high; `TweaksBehavior_Soiree_*`'s
  `m_DesignatedSlot`): high, Perform, gives way to a search, a remark, a fight, a fright, but not
  to a guard only turning to look (Notice); low, Act, to that too; and in a few brains (Piero's,
  Sokolov's, the Whalers', `TweaksBehavior_Soiree_Comply`) to none of them. What takes a
  character's body from it ends any (`m_bCancelSoireeUponEntry`: dead, choked, assassinated,
  thrown, stunned, possessed), a blow too unless its group minds none (`bDisableHitReact`, 322
  groups); a group whose `CanInterruptMatinee` is off (31) leaves the rest at it, and a scene with
  one of its characters down never begins. Its props are hidden or let fall as they say
  (`bHideOnInterrupt`, 906: cigarettes, cups; `bBecomeDynamicOnInterrupt`, 20). Before, only scenes
  held in a loop or of low priority broke off, whatever roused their characters: Havelock shot on
  the lighthouse's jib left Emily standing in the air beside him, and the high-chaos ending could
  only be lost.
- **Emily on the ledge** (the high-chaos ending, `L_Lighth_HighChaos_P`): Havelock stopped, she falls,
  hangs by the edge and can be caught till she lets go. For it a scene's clip whose root moves its
  character (`MRMM_Translate`) moves it up and down too; a trigger used
  (`SeqEvent_Used`) shows its `InteractText` ("Catch Emily", "Sewer Hatch"; before, "Use") from as
  far as its `InteractDistance` where that is past Corvo's reach, only while its event and its touch
  are on, and goes with whom it is hung on (`SeqAct_AttachToActor`); and no one starts a fight with
  Corvo while a cinematic holds him, even one the scripts keep aware of him
  (`DisSeqAct_AIPsychicAttention`; our reading: the scripts make Havelock neutral only as he takes
  Emily up, four seconds into the scene).
- **Corvo's things taken** (`DisSeqAct_BackupAndClearInventory`): his sword, pistol, crossbow, Heart,
  coins, runes and notes with the rest, but for what the op keeps (`m_SkipTheseItems`,
  `m_SkipTheseAbstractItem`, `m_SkipTheseUpgrades`, `m_bSkipAllChapterNotes`): the Whalers leave him
  the Heart, his runes, his notes and what is sewn into his coat, and he wakes in the Flooded District
  with no blade till he finds one or his gear. Before, he kept his weapons, and lost his armour,
  charm slots and spyglass. A start loadout gives the weapons it lists and no more
  (`Twk_PlayerLoadout_Flooded`: the Heart alone). The pistol is his once found, given, or bought from
  Piero ("Corvo's Pistol", `m_pAddItemIfMissing`); before, it came with the crossbow. What the scripts
  give him comes to hand unless told not to (`DisSeqAct_AddInventoryItem`'s `m_bEquipNewItem`: the
  Heart in the Outsider's dream), and the dream leaves him no mana elixirs
  (`eDisElixirOp_SetElixirCount`), where it gave him one.
- **Eyes shut in scenes** (`InterpTrackFaceFX`, 21 groups): Lizzy Stride asleep in the pillory, Sokolov
  carried off in the boat, Emily in her nightmare, Campbell dead in his chair. Before, they stared.
- **Ropes paid out** (`InterpTrackVectorProp`'s `DrawScale3D`): Kaldwin's Bridge's drawbridge hangs by its
  cables and its counterweights by theirs as it goes up, as do the Tower's boat lift and the
  refinery's; before, they stayed the length they were placed.
- **Long subtitles in parts** (the HUD tweak's `m_SubtitleMaxChars`, 156; `DisSubtitle`'s
  `m_TextPartsRatio`, how it is shared out our reading): 348 of the lines, the Lord Regent's
  confession and the audiographs among them, show so many letters at a time, broken between words,
  each part for its share of the voice. Before, the whole of it ran off the bottom of the screen.
- **Where a character looks** (`InterpTrackLookAt`'s and `DisSeqAct_NPCTrackTarget`'s `m_LookAtInfluence`
  and `m_SpeedFactor`; talk's `m_LookType`): with the head alone (1,518 of the scenes' keys), torso and
  head, or the eyes, as fast as told, laid by the same look-at grids as its other looks and at the
  other's head, up or down to it (Emily to the Loyalists, and they to her). Before, a scene's look
  turned neck and back about the upright alone, always both.
- **Scenes wait for their walkers** (`InterpTrackLocomotion`'s `WaitForGoalReached`, on unless told): a
  scene is held at a walk's end till its character is there (ten seconds at most), who stops as far
  off as told (`m_fTargetStopDistance`) and goes at its own gait's pace; before, it played on from
  wherever they had got to. Those of `m_bForcesUndrawBeforePlaying` (147) have empty hands.
- **Whom a line is said to** (`DisConv_Blurb`'s `m_SpokenTo` and `m_LookType`; 13,900 of the maps'
  60,300 lines): its speaker looks at that one, Corvo, the one it talks with or another of three, with
  its head, its eyes alone, turning to face them, or at nothing (the guards muttering to themselves),
  till its next. Before, a speaker looked at the first of the others whatever it said, or at Corvo
  within 6 m. A line's `m_fBlurbEndDelay` holds back the next (Campbell and Curnow over the
  poisoned glass, up to 10 s); one with no voice recorded says nothing and shows nothing (499, in
  voices a map hasn't loaded), where its words stood as long as they take to read. "Talk" goes while
  the one it offers is having a conversation. `dhtool patch-dialogs DIR --force` gives cooked maps
  this.
- **How far Corvo reaches** (`Twk_Pawn_PlayerInput`'s `m_fUsableObjectDist`, 300 uu, and
  `m_fUsableObjectExtentBroad`, 10 uu; `interact::USE_REACH`, `USE_WIDE`): everything he uses, takes,
  carries, talks to, disarms or drinks from answers up to 3 m from his eyes, under the crosshair or
  10 cm beside it: a door on its panel however it stands open, a character on its body, a trigger on
  its cylinder. Before, each had a reach of its own from 1.7 to 2.6 m, a door answered anywhere within
  53 degrees of a point over its foot (the wall and the drawer beside it too), and people within 41.
- **Using things with something in hand** (`m_bUsableWhileCarryingSomething`): doors, levers, valves
  and sockets answer Use with a prop or a whale oil tank carried, but for the ways out to other maps
  and people. Before, Use let go of it whatever he looked at.
  A key's use is told (`DisKeyRing.m_UseMessage`: "You used: Drawbridge Cell Key"), and the levers and
  valves told to are used as they are unlocked (`m_bUseUponUnlocking`), not at a second press.
- **Corvo's hands put away and drawn** (`hands.rs`): holding Use with nothing before him to use puts
  away the sword and what is in the left hand (`Twk_Pawn_PlayerInput`'s `m_fUnequipButtonTime`,
  0.3 s; `Sword_Ready_UnEquip`, `Powers_Ready_Unequip`): he walks a tenth faster, sees more, and the
  Boyles' guests stop asking him to. Attacking or using the left hand draws both and does no more;
  blocking has the sword up at once; while they are still going down only the hand asked for comes
  back, so one can be kept without the other; the wheel and the shortcuts bring the sword with what
  they take. Each hand remembers its own (`DisEquipUsageInfo.m_iReequipSlot`), in saves too. The
  scripts empty each by itself (`DisSeqAct_EquipItemType` with `m_PreferredUsage`), at once with
  `m_bDoInstantly`: Daud bleeding his hand on Timsh's altar keeps the sword he cuts it with, and both
  hands are empty round the Hound Pits. Before, nothing could be put away, the left hand's emptying
  took the sword instead, and the left hand stayed up all through the Hound Pits.
- **What order the scripts run in**: as the engine's `ExecuteActiveOps` runs its stack (0x00700740,
  0x006e5050, as roshan's r614/blink research decoded it): the op on top with every input it has been
  given, then what its outputs reach, the first link of the first output next, so that all an op leads
  to is done before its neighbour's turn. A gate told to close as something comes in is closed first,
  and one given the same input again takes it once that is done. Before, all of one step ran before
  any of the next, each input by itself: Lord Shaw's duel was counted down twice over.
- **The Whalers' Teleport Spell** (`DisTweaks_NPCTeleportSpell`, its workings as roshan's r614/blink
  research decoded them; `teleport.rs`): the caster burns away where it stands over 0.45 s
  (`m_fDisappearanceFadeOutTime`: its skin's `F_Firy_Amount`, `m_ScalarParameterName`, from 1 to 0,
  its lights' passes with it), black ash flying up from its spine and limbs
  (`m_BoneSpecificDisappearanceFXs`: nine bones, `Assassins_Disap_Spine_01` and `_LegArm_01`), and
  comes together over 0.3 s where it goes (`m_fReappearanceFadeInTime`, `Assassins_Appear_...`),
  doing nothing else meanwhile. So do the assassins in a fight, Daud's summoned one once it has
  saluted, and those the scripts have do it (`DisSeqAct_NPCDoTeleportSpell`, 401 of them): turned as
  their destination is, nowhere on the way for `m_fReappearanceDelay`, in their own time where told
  to (`m_bAlwaysOutOfBendTime`), "Success" told once the last is there and "Interrupted" of one kept
  from it, the dead taken away by it. `DisSeqEvent_TeleportSpell` hears of the going and the coming
  apart. The assassins crossing the roofs to the Empress go from ledge to ledge at the pace the
  scripts give them. Before, one was in the other place the next frame, a puff at its feet, and
  "Success" came at once; the dead stayed. `dhtool patch-effects DIR` gives cooked maps the limbs'
  ash. `DH_WHALER_LOG`.
- **Characters sent somewhere** (`DisSeqAct_AIGoToActor`, `DisBehaviorGoTo`; 780 in the maps, its
  workings as roshan's r614/blink research decoded them, 0x00ae4de0, 0x00aedc00, 0x00b4abb0): they
  walk or run there (`m_DesiredMovementSpeed`), up to the spot itself, after it if it moves
  (`m_bTrackMovingTarget`), turn as it is turned (`m_bAlignRotation`) and make it their home
  (`m_bSetNewHomeActor`; on a route's nav point they take up its rounds). "Success" is told once the
  last of them is there, "Failed" of one with no way there over the navigation mesh, "Interrupted" of
  one roused on the way, unless it isn't to be (`m_bInterruptable`); one in a scene goes once it is
  over, and a scene of low priority (`ESAP_LowPriority`, `ESAP_Distractor`) breaks off for it. Those
  on their way are kept in saves. Before, "Success" came 4 s after being told, wherever they were,
  they walked at best, and one on its rounds never went. `DH_GOTO_LOG` follows them.
- **Level-script world actions**: patrols (`DisSeqAct_AISetPatrol`, from a route's nav point; see Patrols), routes switched on and off (`SeqAct_Toggle`), senses (`DisSeqAct_AISetSenses`: blind, deaf), dispositions (`DisSeqAct_SetDisposition`: ally / neutral / enemy, reciprocated or one way, set, cleared or all cleared, between Corvo, factions and characters; kept in saves; a side not linked is the op's own list, `Targets` or `m_Recipients`: 60 of the maps' 380 name one so, 20 of them in the Tower's return, and before did nothing; characters already fighting stop once the scripts make peace between them, where before a foe once picked was fought to the death: the slaughterhouse's Overseers killed Billie Lurk so, and the mission stood still), `DisSeqAct_LimitPawnMinHealth` (an unset `m_MinimumHealth`, the class's 0, lifts the limit, as the scripts do after wounding someone to 1: before, it kept them at 1 for good; an assassination, a finisher or fire takes the one it holds down to its minimum, not past it: Brigmore's dream Corvo, held at 10, gives way to the real one once an assassination or a blow brings him to it; before, such a blow went nowhere and the dream never ended), `SeqAct_ChangeCollision`, the security devices (`DisSeqAct_WallofLightControl` off/on/toggle/polarity, `DisSeqAct_AlarmBell`, `DisSeqAct_PlugWhaleOilBattery`), `DisSeqAct_GivePickup` (its tweak's ammunition, coins, runes, charms, items and tutorial notes, cooked onto the op) and `DisSeqAct_GameOver` (the original's "Game Over" with the script's reason). Also object lists (`SeqAct_ModifyObjectList`, `SeqAct_IsInObjectList`), `SeqAct_Timer`, `DisSeqAct_GetAbstractItemQuantity` (how many rat viscera Corvo carries), `DisSeqAct_BendTime` (the scripts' own stopped time), `DisSeqAct_CancelPlayerActivePower`, `DisSeqAct_NPCMarkForVanish` (characters gone once out of sight), matinee fog tracks (`DisFogComponent.Opacity`, planes, height), `SeqAct_SetMaterial` (the new material cooked onto the op and made for each target surface at load, with that surface's lighting), `SeqAct_SetMatInstScalarParam` (the material instance's parameter slot, by its cooked name, in every material made from it: the Outsider's shrines fade in, Corvo's mark glows), `DisSeqAct_ToggleHUDElement` (the HUD's health, mana, equipment and crosshair: the Tower's opening shows none), `DisSeqAct_NPCTrackTarget` (heads follow Corvo), `SeqAct_GetDistance`, `DisSeqAct_Add/RemoveInventoryItem` (characters' swords and guns; Corvo starts the Tower unarmed and is handed a sword when the assassins strike), `DisSeqAct_Lock` on usable objects (and their keys), `DisSeqAct_SetIgnoreDeath` (the targets' deaths go unnoticed, by everyone or by its "Optional Ignorer"s, and are kept in saves: Lord Shaw's in the duel the party allows, the guards' in the Flooded District's gatehouse, the weepers' at the Hound Pits; before, it kept them from dying, so Shaw's duel could not be won and the Hatters holding Thalia in The Knife of Dunwall could not all be put down), `DisSeqAct_AIRingAlarm`, `DisSeqAct_RemoveAbstractItem`, `DisSeqAct_PlayerTrackTarget` (Corvo's view turned and held on someone), `DisSeqAct_EquipItemType` (empty hands in the Hound Pits: attacking or blocking draws the sword with its equip clip; a pistol, crossbow or the Heart selected), `DisSeqAct_AttachPickup` (a key hung on someone's belt, pickpocketable), `DisSeqAct_ToggleTutorial` (see the game's own tutorials), `DisSeqAct_SpawnCameraLensEffect` (the effect tweak's particle system cooked onto the op, held before the eye and turning with it at a third of UE3's 90-unit distance, nearer or further for the view's field of view as `EmitterCameraLensEffectBase` does (made for 80 degrees): rain on the lens, the Hound Pits sickness, water after a dive; looping ones run until "Stop Looping" or their life span, then "Finished"), `DisSeqAct_SetRainEmitter` (see Rain), matinee light `Brightness` tracks (the light's passes, its characters' passes and its Bevy light; the dominant sun's colour for the Lighthouse's lightning); events for line of sight (`SeqEvent_LOS`), patrol points reached ("From Patrol Behavior" on a character's rounds, "From Guard Behavior" for one keeping its post there: Streets1's posted guards start their idle scenes by it; older points' lone "Out" only from patrols and passers-by), possession started / finished, props picked up, broken and knocked about (`SeqEvent_RigidBodyCollision`, over its `MinCollisionVelocity`), characters' behaviours starting (`DisSeqEvent_BehaviorStarted`: the class in the highest of the brain's slots taken, matched exactly, each time one becomes the current behaviour, a patrol resumed after each fright, a search after a fight, as the original's behaviour selection does, 0x00B17100: escaping a blast or a plague cloud, panic, Corvo's magic, an alarm run, the type's own combat class, rats, a remark (`DisBehaviorReact`), a scene (`DisBehaviorSoiree`: the Flooded District's gang have their lines' gestures switched off in one and on again as their rounds resume), search (the people's in place), noticing, the scripts' search (`DisBehaviorPatrolSearch`) and patrol), touches that take no notice of a Blink (`m_bIgnoreBlink`, three volumes of the high-chaos finale, by which its scripts know whether Corvo is on the bridge or near Havelock: while a Blink moves him they stay as they were, and are looked at again as it ends, our reading; before, it wasn't read, and one flown past could be touched if a frame fell inside it, though a Blink through the bridge's, tried on both builds, touched it on neither), whale oil receptacles plugged / unplugged, whale oil tanks hurt but not burst (`DisSeqEvent_WhaleOilBattery`'s "Damage Taken": three of the second streets' tanks have another made at once; before, only once they burst), and characters' attention stepping up or down (`DisSeqEvent_AttentionIncreasedTo` / `DecreasedTo`: one event per level passed, head track and turn to face too, as the original's level stepper fires them, 0x00B26B30. The trials' scripts, Mystery Man's and Thief's, watch for being noticed). Named variables resolve within their own sequence first (each prefab's). Events take their
  class's trigger limit when the level leaves it unset (`MaxTriggerCount`, cooked from the
  class default: remote events and dialogue outputs are unlimited; at UE3's base of 1 a
  dialogue's second output and every repeated remote event were lost). Touch events answer
  characters too where `bPlayerOnly` is off (Emily reaching the gazebo, guards walking through
  a trigger, with them as the instigator), only the kinds `ClassProximityTypes` names (188 are
  for Corvo inside a creature, the possession proxy) and none `IgnoredClassProximityTypes`
  names; one turned on around Corvo fires at once (`bForceOverlapping`).
  `DisSeqCond_CompareTweaks` compares a character's pawn tweak (exact, or a variant);
  `DisSeqCond_IsDoorOpen`. Also `DisSeqAct_SetPlayerHealth` / `Mana`, `ModifyElixirCount`,
  `GiveUpgrade`, `RemoveKey`, `SetObjectiveHidden`, `TogglePowerWheel`,
  `SeqAct_AccessObjectList` (an empty list gives no object, and `SeqCond_CompareObject` finds no
  object equal to no object, every A against every B as UE3 compares them, as the scripts' loops
  that take an entry and remove it until none is left need to end; before, the last entry stayed,
  an empty A never matched, and Corvo's blink-point search in The Brigmore Witches' opening fight
  spun 20000 steps in a frame) and `DisSeqAct_TriggerExplosion` (the explosion tweak's blast
  cooked onto the op: the Prison's outer door). Also
  `SeqAct_SetPhysics` on props, `DisSeqAct_OverridePossess` (the possession tweak cooked onto
  the op through Arkane's tweak inheritance, `m_FallbackChainCooked` and `m_FallbackSkip`:
  Slackjaw and the bridge's guards can't be taken, the Art Dealer can, for so long, and Corvo
  comes out at the scene's exit point). Conditions: `DisSeqCond_IsSentinel` (false: the test harness's branch was swallowing the real one in 25 maps), `DisSeqCond_IsDLCUnlocked` (the installed `DLC/PCConsole/DLCnn`), `DisSeqCond_PawnIsPossessed`. `DH_SCRIPT_WORLD_LOG`.
- **Rain**: `DisSeqAct_SetRainEmitter` makes the level's rain emitter the camera's rain box, as the original's `DishonoredPlayerCamera` does. Arkane's native modules are reproduced: `DisParticleModuleRainDrops` keeps `m_NumRainDrops` drops in a box about the eye at the emitter's rate, with the module's start size, velocity (wind), colour and alpha, fading in at `m_FadingRate` and stretched by `ParticleModuleSizeMultiplyVelocity`. Each drop falls until it leaves the box or meets the highest surface over its 1 m column (found by rays from above, cached about the eye), where `DisParticleModuleRainImpacts` splashes at its emitter's rate. A roof over the eye sends the scripts "Rain Stop", and the open sky "Rain Start" after `m_fRainStartDelay`; the scripts put rain on the lens with those. Other rain systems draw nothing. `DH_RAIN_LOG`.
- **Fighting off a swarm**: someone a swarm is eating alive (a wild one's, or Corvo's Devouring
  Swarm) flails at the rats, `Sword_SwarmAttack_In` then `_Loop` while they stay and `_Out` once
  they are gone (`Empty_SwarmAttack_*` with its hands empty), rather than flinching at each bite.
- **Rat repulsors** (`DisRatRepulsor`): swarms keep out of their radius, and the Devouring Swarm can't be summoned inside those that forbid it. Swarms shun lit fires too: a toggleable light's `DisRatLightComponent` (`m_pRatLightComponent`, `m_fRadius` 100 uu) keeps them out while the light is on, and lets them by once the scripts put it out.
- **Wolfhound leaps** (`Twk_Inv_WolfhoundBite`'s contexts): a wolfhound has two.
  - Its arm attack (`DisTweaks_WHArmAttack`): from 2-4.5 m, within 35 degrees and 0.3 m of
    height, every 8-12 s. It leaps (`Attack_ArmAttack_JumpGlide_Minigame`, landing at his arm as
    its clip ends) and, with him within `m_ArmGrabRange` 1.5 m, bites his arm and holds on
    (`_GrabArm_`, `_GrabLoop_Minigame`). Its teeth take 5 every 0.75/0.5/0.25/0.125 s by
    difficulty until he breaks free with 1/2/3/4 presses ("Mash [Left Mouse Button] !": its `m_LoopSettings`,
    `DisTweaks_Minigame`'s 3 presses and 0.5 s where they say none). Then it is thrown off
    (`_GrabOut_`), or it carries on past him (`_GrabMiss_Minigame`), carried as its clips go.
    His arms play their side of it (`Ply_WolfhoundAttacks_as`, cooked where the level's script
    package has it: `Sword_ArmAttack_GrabArm_Minigame`, `_GrabLoop_`, `_GrabOut_`). Dead in its
    teeth, he goes down with `Sword_ArmAttack_TransToDeath_Minigame` and
    `Sword_WolfhoundDeath_Minigame` as it makes its kill (`Attack_ArmAttack_TransToKill_Minigame`,
    `Attack_KillPlayer_Minigame`).
  - Its jump attack (`DisTweaks_WHJumpAttack`): from 5.5-8 m, within 15 degrees and 1 m, every
    20-30 s. It springs at him (`Attack_JumpAttack_Jump_Minigame`) and, landing on him, knocks
    him down for `m_DamageOnKnockDown` (7/10/15/20 by difficulty): his arms thrown by the side it
    came from (`Sword_KnockdownFront`, `_Back`, `_Left`, `_Right`; `Empty_` empty-handed), down
    for their 0.7 s. Not again within his combat tweak's `m_fMinTimeBetweenPlayerKnockdowns`
    (7 s) of the last: then the landing is a strong hit (`m_bDoStrongHitsWhenKnockdownIsPrevented`:
    `Sword_BigHit_*` by its side), still hurting him; before, he was knocked down every time.
    Then it steps back (`_StepBack_Minigame`). Killed by it, he goes down with
    `Sword_JumpAttack_TransToKill_Minigame` and `Sword_WolfhoundDeath_Minigame` as it makes its
    kill (`Attack_JumpAttack_TransToKill_Minigame`).
  Once one has used either on him, no other does for its inhibition (DefaultAI.ini's
  `m_fInhibitionTimeWHArmAttack` 8 s, `..WHJumpAttack` 30 s). Up close they bite with their weapon's own moves (`DisTweaks_NPCAttackMedium`, `..Left90`,
  `..Right90`), holding at the bite's ideal reach (2 m) and backing off inside it (their
  MeleeChase / Engage, as roshan's r614/blink research decoded it). Script `spawn NAME` starts a level-script spawner (a kennel's hounds). Seeing
  Corvo they bark at him (their `DisTweaks_Item_WolfhoundBark`'s `DisTweaks_WHBark`, a taunt of
  theirs: one of `Attack_IdleBark01`-`04`, each with its `Snd_Wolfhound_Bark`), standing for it;
  with him out of their reach, above them or below, they keep where they can bark at him, just
  past its least reach (our reading of `DisNavMeshGoal_WolfhoundBarkPosition`). Each of those barks
  is a cry for help heard 30 m off (their clips' `DisNotify_MakeAINoise`), so a hound barking up at
  him on a ledge brings the guards; before, only its bared teeth told them.
- **Rats underfoot** (`DisBehaviorRatStomp`, `DisTweaks_NPCStomp` 2.5 m): people stamp on the rats that come near (their `..StompRat` clips and "rat" attack bark), killing those still under the heel. A rat killed (stamped on, cut down, blown up) dies with its clip (`Death1`, `Death2`) where it fell and lies there 20 s (our reading) before it is gone. A guard set upon by a swarm calls for help (a rat-swarm noise, `m_SwarmCallForHelpLoudness` 20 m, at most once a second, as roshan's r614/blink research decoded it): others of its side within earshot that fight rats (`DisBehaviorCombatRatSwarm`: guards, thugs, Overseers, whose brains commit at once) come to the rat on it and stamp, until the swarm leaves it be; a fight with Corvo outranks it.
- **Rats come for the bodies left lying** (`DisRatSwarmGlobalManager`, `Twk_RatSwarmGlobalManager`;
  its tick and what it calls decoded for this rewrite, after roshan's r614/blink notes of it): while
  a body lies 5 to 30 m from Corvo (`m_fMinCorpseDistance`, `m_fMaxCorpseDistance`), a wait of 60 to
  300 s runs down (`m_fMinSpawnDelay`, `m_fMaxSpawnDelay`), and 20 rats (`Twk_RandomRatSwarm`) appear
  out of his sight, 10 to 50 m from him, by the nearest way to it, run there and eat it. With
  nothing left to eat they run off after a second, and the next wait begins; one such swarm at a
  time, for the body that fell first. None come where the map has them off
  (`DishonoredMapInfo.m_bEnableRandomRatSwarm`: 13 maps, the prison, the brothel and Lady Boyle's
  party among them) nor to a body in a room that keeps them out (`DishonoredAudioVolume`'s
  `m_bAllowRandomRatSwarm`: 340 of 2,379), nor to one he carries. Before, a body left in the
  street lay there untouched unless a level's own swarm was near. `DH_CARRION=<seconds>`: that wait
  instead. A swarm's settings are read with their class defaults too now.
- **Making off from grenades** (`DisBehaviorEscapeExplosion`, `AI_BhvrTwk_EscapeExplosion`'s default tweak): a character that sees a live grenade within 3 m (`m_fEscapeThreatRadius` 300 uu) and 45 degrees of its facing (`m_fDiscoveryAngle`) is startled (`m_fSurpriseChance` 1: `Empty_Surprised_Front` or, sword drawn, `Sword_Surprised_Front`, on its upper body) and runs to 6 m clear of it (`m_fExplosionClearance` 600 uu), above any fight, following a grenade that rolls, for at most 5 s (`m_fEscapeEndTimer`) and 1 s after it goes off (`m_fEscapeThreatTimerAfterExplosion`), with its "grenade!" bark (`ESCAPE_IMPENDING_EXPLOSION`). Not its thrower, nor one it's stuck to.
- **Wall of light eyes**: the eye above each wall (`DisDetectionEye`) shows what it sees in its detection cylinder with its tweak's materials: white with nobody about, red at someone the wall would burn (with its detection sound), blue at someone it lets pass, dark when unpowered. A device's receptacle is the nearest of its name (sublevels reuse actor names), and its meshes those of its name about it (before, a device took every mesh of its name: Tower Return's two alarm bells each held the other's meshes too, their boxes 110 m across, as did Kingsparrow's receptacle and tank and Bend Time Massacre's tanks). Script: `wall [D]`.
- **Tripwire traps**: the wires strung across passages (`DisTripwire`) snap when Corvo walks into them (jumping, Blinking or a small creature passes) and raise their `DisSeqEvent_Tripwire`; the level scripts fire the launchers (`DisSeqAct_ActivateProjectileLauncher`), which shoot at their target point on their sequence's fire notify: the whiskey launcher's explosive arrow bursts on what it strikes (`TrapArrowExplosion_twk`), the bolt launcher's bolt wounds. A launcher not yet fired can be disarmed, and, fired or not, gives its ammunition once (`m_HarvestedAmmo`: an incendiary bolt or a bolt). Sprung and disarmed traps, and broken or moved props, are kept in saves. A trap belongs to its sublevel: until a streamed sublevel loads (the trials' later rounds, say) its traps aren't there, hidden and inert, and they go when it streams out. Script: `trap [wire|launcher] [D]`, `stream NAME [out]`; `DH_TRAP_LOG`.
- **Music boxes**: a musical Overseer carries its music box on its `MusicBox` socket, held in
  both hands as it walks or stands (`Musicbox_Idle` on its upper body) and cranked while it plays
  (`MusicBox_PlayMusic_In`, `_Loop`, `_Out`), as roshan's r614/blink research read `DisWepMusicBox`;
  it fights by kicking (`MusicBox_Attack_KickMedium`). The box is a rig of its own
  (`Overseer_MusicBox`, five bones: its crank, levers and lid): it plays the clip of the name its
  wearer's arms play, from the same time (`Overseer_MusicBox_as`), so the crank turns as the
  Overseer cranks it, and it rests between (`Musicbox_Idle`).
  A musical Overseer fighting Corvo plays the protective tune, and so do the
  levels' tune sources (`DisProtectionTuneSource`): within 6 m the world sways, within 4 m
  Corvo's powers fail (`DisTweaks_Tune_Protection` radii and sounds, cooked from the music
  box's `DisTweaks_NPCTune_Protection`). They fail as well, without a sound, in a
  `DisDLC07MagicSuppressionVolume`, asked with the tunes (0x00BD7390, decoded for this rewrite): one
  in The Brigmore Witches' Coldridge (the Draper ship's has no shape). Within the disorient radius the world takes on the
  tune's grade (the `MusicalOverseer` screen effect: Corvo's `m_MusicalEffectUberParameters`, which
  his `Twk_Pawn_Corvo_Release` leaves to its fallback `Twk_Pawn_Corvo` (`m_FallbackChainCooked`):
  a blue cast at half opacity, half greyed, exposure 1.25, gamma 1.5, film grain 10), in at
  `m_MusicalEffectSpeed` (6 a second) and out over `m_MusicalEffectFadeOutTime` (0.7 s). The cooker
  now reads that fallback; before, the grade was missing and only the sway showed. Facing Corvo within 20 m and 45 degrees the Overseer
  plays its combat tune at him (`DisTweaks_NPCTune_Combat`, `Music_Amp_Damage`), whose
  musical damage (90 every 0.3 s) tears through the rats of a swarm in the cone; it stops a
  second after he leaves the cone, five after he's out of sight. It hurts Corvo too, in its cone and
  sight: each 0.3 s its 0.3 x 90 less his `MusicDamageResilience` (0.96 / 0.93 / 0.90 / 0.86 by
  difficulty: 1.9 a tick on Normal), and pushes him away (`m_fRepulseForceRange`, 10 m/s a second at
  its 20 m reach to 30 up close), as roshan's r614/blink research decoded the tune's tick. Before,
  it harmed only rats.
- **Physics props**: the levels' movables (`DishonoredMovable`: bottles, pans, cups, helmets)
  are physical, at rest until disturbed: held still where the level put them, as UE3's rigid
  bodies start asleep, until something moving touches them (a thrown thing, a falling body, a
  woken prop) or a blast, a blow, a gust, a hand or the scripts wake them. (Simulated from the
  start, the many not quite on their shelves fell as each level began, some a metre to the
  floor, and the guards near them went to look: Galvani's guards searched his house before
  Corvo arrived.) The light ones are picked up ([Use]), dropped
  ([Use]) and thrown ([Attack], at `ThrowStrength`). Their knocks sound, spark and carry to
  the AI as the original contact system (`Dis_ContactSystem`) has it for their contact type
  against the world or a body; a hard enough knock (`m_fMinSpeedToBeDamaged`, or `...OnDrop`)
  breaks them (`m_Steps`: the sound, the AI noise, the effect, the pieces), and so do blades
  and bullets. The breakables in the way (`DishonoredBreakableNavBlock`: crates, planks) stay
  put until blades, bolts, bullets or blasts wear down their `m_Health`. Each of their steps
  is taken as their health falls to its `m_HealthThreshold`, as the original's breakables
  choose them (0x00A284B0, decoded from the user's Dishonored.exe for this rewrite): a plank
  cracks at 20 of its 30 (its cracked mesh in place, its sound and alarm) and breaks at 10.
  The scripts hear each step (`DisSeqEvent_BreakableBroken`: "Broken 100%" for the last,
  "Broken 50%" for the one before it, as 0x00A34460 numbers them: Granny Rags' trap door's
  boards cracking). Moved and broken props, and how far the breakables are through their
  steps, are kept in saves.
- **Breaking doors down** (`DisTweaks_Door`'s `m_Health`, `m_DamageThreshold` and
  `m_pBreakSteps`): Wind Blast and blasts wear down the wooden and glass doors (a blow under
  the threshold leaves no mark); at its last step's health threshold the door's last `m_DoorBreakSteps` plays
  (the wood's or glass's sound, the AI's alarm, the splinters at its `brk` socket, the pieces
  flying) and the doorway is open. Broken doors stay broken in saves. The doors that don't
  break that way (metal, sewer and cell doors, the window doors) Wind Blast slams open instead,
  away from the blast, at its slam force (`m_fSlamWindblastForce`, 0.5 of its share at the
  door): its slam clip's swing (90 degrees in 0.2 s, back to 82, settled by 1 s) and its sounds,
  "SlamOpenCW" / "SlamOpenCCW" for the scripts as it settles, no one's doing; a locked one, or
  one under that force but at its rattle force (0.3), only rattles (0x00A2D730, decoded for
  this rewrite).
- **Taps and fountains** (`DisWaterSource`): [Use] "Drink" turns the valve and runs the water
  (the tap's own "Use" sequence: its sounds and stream); the Water of Life and Spirit Water
  charms make a drink give back health or mana (`WaterDrinkingHealthBonus`, `...ManaBonus`).
- **Locks and keys**: doors locked in the level (`m_bLocked`) stay shut until Corvo has one
  of their keys (`m_MatchingKeys`, by name: "Golden Cat Master Key"); keys come from key
  pickups (`DisKey_Base.m_Name`), pockets and the scripts (`DisSeqAct_AddKey`; one the scripts take, `DisSeqAct_RemoveKey`, and give back at once stays: the Geezer at the Draper's Ward mill takes the Sewer Access Key and hands it over as his scene ends, and before, the taking was applied after the giving, so the sewer door stayed locked and The Brigmore Witches stopped at "Travel to the Drapers Ward Sewer"), go on his
  ring (kept in saves) and unlock the door on use, its scripts told (`DisSeqEvent_Lock`
  "Unlocked", which 19 doors' scripts in 13 maps listen for; before, only usable objects told
  theirs, and the Lighthouse's ending never came: Emily's room unlocked with the key from
  Havelock starts her rescue, the end of the mission and the epilogue, which now play through).
  A door says what its tweaks say: its name
  (`m_Name`: "Door", "Unbreakable Door") over "[F] Open" (`m_InteractText`), "[F] Close" (its
  close move's `m_InteractTextOverride`), "[F] Unlock" with the key (`m_UnlockInteractText`),
  and locked its own line (`m_FocusLockedMessage`: "Locked", "Blocked from the other side",
  "Golden Cat Master Key needed"); tried while locked, its `m_LockedMessage` if it has one
  (most say nothing but their sound). Lockers and the other usable objects likewise ("This
  locker is locked"). Things lying about give their own prompt (their interactable's
  `m_InteractText`: "[F] Pick up", food's "[F] Eat"); on a body or in a pocket, the HUD's
  "[F] Loot" (`m_InteractionTexts[30]`). What the scripts make usable says its tweak's words
  too, as the doors do: its interactable's name over its `m_InteractText` (Brigmore's crypt door
  "Door to Brigmore Manor" over "[F] Open", a "Safe", a "Switch"; `dhtool patch-usables` writes
  them into the cooked maps: 546 usable objects in 54 maps). Before, every one said a bare
  "[F] Use".
  One whose tweak names nothing says the HUD's "[F] Use"
  (`m_InteractionTexts[27]`), with the crosshair on its mesh and nothing before it (before, the
  line of sight ran to its origin, which for a cabinet lies within it: the Rothwild
  slaughterhouse's time clock, Daud's way in by the main door, could never be used; and the big
  double doors, 5 m high, were taken for walls and focused only looking down at the foot of the
  doorway: 29 ways out to other maps, Boyle's front doors, Galvani's, the art dealer's, the
  Tower's and Brigmore's among them); one whose
  scripts answer its use without an item ("Used But Missing Abstract Item") wants the item whose
  pickup sets the story flag they ask after (the clock wants the Time Card: without it, its task
  to find one; with it, the slaughterhouse; our reading of the scripts, its usable tweak, which
  names the item, being uncooked for an object with nothing to animate). Likewise one the
  scripts unlock (`DisSeqAct_Lock`'s Unlock, on a story flag) whose use answers "Used But Locked"
  starts locked, says "Locked", and used answers so until the scripts let it open (the
  Distillery District's doors into the art dealer's, Galvani's and the Golden Cat, open from the
  street once Corvo has come out through them; the Tower's; our reading, as their
  `m_bLocked` isn't cooked); the scripts' locks on them hold and are kept in saves. Before, all
  of them opened at once, the way ahead before the scripts allowed it. Those locked of
  themselves (the actor's own `m_bLocked`, 24 the scripts use across the maps) now start locked
  too, with the keys that open them (`m_MatchingKeys`) and their tweak's unlock and locked sounds
  and words (`m_pUnlockSoundEvent`, `m_pUseWhileLockedSoundEvent`, `m_LockedMessage`: "Golden Cat
  Master Key needed"): with the key on his ring the prompt is "Unlock" and a use unlocks it, the
  scripts hearing it (`DisSeqEvent_Lock` "Unlocked"). Before, the Golden Cat's VIP door let Corvo
  out to the street before he had unlocked it with the Madam's master key, so the scripts never
  heard it unlocked, Emily never left with him and the mission stopped at "Unlock the Golden Cat
  VIP door"; now it goes on to "Meet Emily and Samuel at the boat". `dhtool patch-locks DIR`
  brings cooked maps up to this. A whale oil tank "Whale Oil Tank" over "[F] Carry", a
  receptacle rewired by hand "Circuitry" over "[F] Rewire" (`SecuritySystems_twk`). Usable
  objects show their name over the prompt (`m_Name`: "Security Door Panel"); a security
  device's circuitry adds its own line under it, "Rewire Tools Remaining: 2" (its
  `m_FocusMessage`, the tools Corvo carries), and once its panel's box is open the circuitry
  inside takes the focus, not the box.
- **Routes by name, the nearest**: the sublevels repeat each other's route and patrol point names
  (Boyle's estate, the Distillery District, Tower Return, Kingsparrow, the Hound Pits); a route the
  scripts switch, or a patrol started from a point they name, is the nearest of that name. Before,
  the first of the name in the map was taken, wherever it was.
- **Patrols** (`patrol.rs`), as the original walks them (`DisBehaviorPatrol`, `DisPatrolManager`,
  `DishonoredRoute`, decoded for this rewrite from the user's own Dishonored.exe, after roshan's
  r614/blink research on the routes' adoption):
  - A character patrols only when asked: its spawner sets it out (`m_bPatrolUponStartup`), or the
    scripts do (`DisSeqAct_AISetPatrol` Start, maybe from a nav point to walk to first). The
    scripts' Stop or a guard order (`DisSeqAct_AIGuard`) ends it, and its route is let go.
    Before, any spawn near a route walked it.
  - It takes up a route (0x00c41590). The route must be active (`m_bIsActive`; the scripts turn
    routes on and off with `SeqAct_Toggle`), of its squad (`m_SupportedSquads` against the
    spawner's `m_Squad`) and not full (`m_Capacity`), with the character within `m_AdoptionRange`
    of the route's own place.
  - The nearest neglected route wins at any distance (one unwalked past `m_NeglectThreshold`, 30
    s; every route starts neglected); else the nearest at all if it has none. Nearest is by the
    closest point. It starts there, or at the next point if already past it. With none to take,
    it stands and tries again.
  - It walks its route by type (0x00afa730): a circle (the class's default) round and round,
    `ERT_PingPong` back and forth, `ERT_Linear` to its end and no further, `ERT_Random` from point
    to random point. Each time round to where it began counts; after `m_PatrolAttentionSpan` (3)
    it goes over to a neglected route if there is one, saying so ("Why is no one making rounds over
    here?", `DDH_PATROL_SWITCH_ROUTE`, 94 voices, the ambient barks' route-switch hook as roshan's
    r614/blink research found it; none said before).
  - It stops only at a point it guards (`m_bGuardForever`, `m_fGuardDuration`, watch points).
    There it faces the point's way (`m_bDirectionMatters`) for exactly its time, or for ever.
    With watch points (`DisGuardWatchPoint`) it looks at each in turn instead, for
    `m_fMinWatchTime`-`m_fMaxWatchTime`, once round in `m_WatchPointOrdering`. Other points it
    walks through. Before, it waited 1-3.5 s at every point.
  - Fighting or searching sets the patrol aside, and the character goes back to where it left it.
    Saves keep it.
- **Distractions**: patrollers stop at the levels' distractors (`DisNPCDistractor`: on
  their routes, by chance, with a cooldown) to play their scenes - the original soirees
  (`DistractionSoiree.*`: leaning on a railing, scavenging, a smoke, retching), their "Loop"
  repeated the distractor's count - then go on; anything alarming breaks it off. The level
  scripts hear of it (`DisSeqEvent_Distracted`: Start on arriving, End as the scene ends or
  breaks off) and run the props' scenes. Arriving, the character may say something of what it
  stopped at (`DDH_DISTRACT_ANIMATE_STARTANIM`, 123 voices, 1,569 lines, none said before): its
  voice's `DisConv_Hook_Distraction` takes the output of the distractor's category
  (`m_DistractionCategory`, by its `m_DistractionLinks`, as roshan's r614/blink research found
  0x00cb0e80 picks it), so a guard at a painting says "Someday, I'll be the one who can afford
  this stuff." or "People have the worst taste.", and searching a table "I know you're here
  somewhere, scum!"; at a distractor of no category (1,606 of the maps' 1,782) nothing.
  `dhtool patch-barks` brings cooked maps' voices up to this. The scripts' `DisSeqAct_AIStartDistraction` sends
  a character to its distractor to play the same scene, from wherever it is, its cooldown and
  chance aside (0x00b63ed0, as roshan's r614/blink research found); its brain's behaviour is
  then `DisBehaviorInteract`. (It had sent them to look about the spot instead: the Tower's
  servant, sent to the railing at the boat's arrival, began a citizen's stationary search, and
  the Tower's script ended the game: "You committed a capital offense".)
  The character plays all of the scene's tracks at once (see the stack above): 1,058 of the
  maps' 1,750 such scenes are a posture with gestures over it (a smoke, arms crossed, warming hands at a
  fire, scratching a belly, a drink), and looks where the scene has it look. The scripts' own
  playing of the scene (`ESAP_Distractor`), which has its props, effects and sounds, keeps to where
  the character is in it, loop for loop. Before, the tracks each restarted the others' clips
  every frame, so the character stood frozen in the first moment of one of them; the props ran
  on by themselves, holding in their loop to the end; and its sounds were made twice.
  `distract GROUP` (scripted runs) sends someone to the nearest distractor with such a prop.
  A passer-by may look at it instead (its component's `m_fChanceToLook`, calm or wary: the prison's
  guards glancing into the cells as they pass, 0.75; Boyle's guests, 0.2 / 0.6), one roll deciding
  between stopping and looking (the two chances over their sum where it passes 1, 0x00b83bb0 as
  roshan's r614/blink research decoded it): its head and torso turn to the spot for the
  distractor's `m_DistractionTime` (2-4 s; now read from its baked lookup table too, the
  distribution object being stripped), or while it is near when it has none, as long as the spot
  lies within 90 degrees of its way; the scripts hear `Distracted Looked At start`. Before, none
  looked. `DH_DISTRACT_LOOK` makes every passer-by look (tests).
  A distractor draws only the kinds of characters it names (`m_DistractablePawnTweaks`, 293), never
  those it leaves out (`m_NonDistractablePawnTweaks`, 364), by their pawn tweak or one it falls back
  on; one that asks for it (`m_bRequireLOS`, 724 of 1,745) only someone who can see it; and no one
  while another is at it or on the way. Those still about it are tried again every
  `m_fDistractionPulseTime` (5 s for most; 1,054 have one), not only as they come within its range.
  Its wait runs from the scene's end as from its start, and whoever has stopped or looked is let be
  for `m_fDistractionCooldownTime` (5 s), as roshan's r614/blink research decoded the component's
  tick (0x00B842F0) and roll (0x00B83BB0). Before, a hound's or an Overseer's spot drew the maids,
  guards were drawn through walls, and one who had walked up while it waited never got his turn. Who
  stops goes right to the spot (the go-to's exact placement): walking there he stopped short with
  his stop's clip, up to a metre off, and was never taken to have come; in Tower Return's halls 13
  of 23 stood about for 10 s and went on without their scene (now 22 of 25 play it, the rest having
  a long way round to walk).
- **Keyholes**: a shut door whose mesh has a keyhole (`KeyHole` socket) shows "Hold [Use]
  Keyhole": a tap opens the door, a hold puts Corvo's eye to the keyhole (the view from the
  far side through the HUD movie's keyhole shape, at `m_fKeyHoleFOV`, the look free (the keyhole
  state sets no angle limits, 0x00AB02C0), its sensitivity held down as `DisTweaks_PlayerInput` limits it:
  `m_fLimitedMouseSensitivity_Keyhole` 7 against the mouse's 13, the pad's 0.5; sprinting, the
  look is held down the same way, to 10 and 0.85) until [Use] again; the level scripts'
  `DisSeqEvent_KeyHoleUsed` fire.
- **Leaning** (Q / E held), as the user's own Dishonored.exe has it (the input's tick 0x00AB3FF0,
  `StatePlayerMasterLeaning` 0x00A76590, decoded for this rewrite):
  - Asked for only while Corvo's whole velocity (falling too) is under `m_fBreakLean_Speed_PC`,
    200 uu/s. Walking (400) and sneaking (275) let it go; sneaking sideways (137) doesn't. With the
    key still down it comes back once he slows.
  - The side held first wins (left if both went down together). Let go, it holds
    `m_fLeanReleaseTime` (0.2 s) before easing back.
  - While leaning the look stays within 60 degrees of yaw and 35 of pitch of where it was as the
    lean began. There is no forward lean on PC as shipped (`Dis_Lean_Toggle` does nothing
    without `m_bUseLeanToggle`).
- **Tallboys' stilts take nothing** (the tallboy's AdjustDamage 0x00B83D60): a bolt, dart or
  flare striking the stilts (`Phm_Tallboy_Legs`: the ankles, knees, feet and claws, not the rider's
  own legs) does no damage and makes it flinch not at all. It strikes them as metal and vanishes
  there, no sticking.
- **Grenades set off**: a live grenade that takes a bullet (Corvo's or a character's) or a
  blast's damage goes off `m_fExplosionDelayOnTakeDamage` (0.2 s) later, its fuse set to that,
  longer or shorter (`m_bExplodesGrenades` damage, 0x00C584F0 / 0x00C582B0). A bolt, dart or the
  sword doesn't set one off.
- **Mask optics**: [Zoom] (Alt) magnifies the view through the mask's lens once Corvo has the
  first optics upgrade, as the post-process graph's zoom lens draws it: `PPG_LensVectors` blurs
  and bends the lens's outer ring into the motion blur's field, `PPG_LensCompose` darkens the
  frame by `AltScreen_Effects.SpyGlass_Lens_01_m` (`MaskOpacity`), and the node's grading
  (neutral colour balance) comes in with it. The lens opens and closes over half a second on a clock
  of its own, turning back from where it is (0x00BEE930): its bend and its frame grow with it, the
  frame to full black, while the blur swings (190 at its widest) and settles at 130, between the
  pawn's `m_fZoomLensEffectMinRadius` and `MaxRadius`. Before, it followed the magnification, bent
  fully from the start, and its frame stopped half dark, the room showing in the corners. The second
  upgrade adds a stronger lens ([Use] while zoomed) and a distance read-out (`SpyglassDistance`).
  The lenses narrow the view to their own fields of view, whatever the options' field of view: the
  first to the empty hand's `m_fZoomFOV` (30 degrees), the second to the second upgrade's
  `ZoomLevel2` (10, read as its field of view: our reading); before, they magnified a fixed 2 and 4
  times, so the first lens framed 45 degrees at the default 90. The view blends to a lens at the empty
  hand's `m_fZoomBlendSpeed` (5, as UE3's `FInterpTo`; before, twice as fast).
  Aiming slows with the magnification, sprinting puts it away, with the original lens sounds.
  With the pistol or crossbow in hand, zooming raises it to the eye (`Pistol_Spyglass_In`,
  `Crossbow_Spyglass_In`), holds it there (`_Idle`), shoots from it (`_Fire`: the item tweaks'
  `FirePistolZoom`, `CrossbowFireZoom`) and lowers it as the optics go (`_Out`). With the second
  pistol accuracy upgrade its shots are the steadier ones (`m_FireAccurateAction`:
  `Pistol_Fire_Accurate`, `Pistol_Spyglass_FireAccurate`).
- **Shader warm-up**: while the loading screen stays up, the world is drawn whole (no view
  culling) until every material's pipelines are compiled, so nothing appears late in play
  (`DH_NO_WARMUP=1` skips it).
- **Spline meshes**: the cables, pipes and rails of the levels' spline lofts
  (`SplineMeshComponent`) are their static meshes bent along each component's Hermite spline
  as UE3's spline mesh vertex factory does it (the mesh's Z along the spline, X and Y across
  in the frame `SplineXDir` sets, scale and roll interpolated), baked at cook time and lit by
  their own lightmaps.
- **Collision**: what stops whom is told piece by piece, as the original's traces ask it
  (`level.rs`'s groups, `Instance.blocks`; how the engine asks was decoded and measured by roshan's
  r614/blink research, the data is read from the levels by our own cook).
  - Every component says which of seven traces it stops (`m_CollisionTraceTypes`,
    `DisPrimTraceMask`: movement of Corvo, of the others, of things; the crosshair, shots, blades and
    sight), through its archetypes and its class's defaults. Of the maps' 189,000 colliding pieces
    60,000 stop no one walking (cables, plates, plaster, shrubs, trim: the levels have plain unseen
    boxes and ramps there instead) and 13,000 stop only that (those boxes). Before, all of them
    stopped everything: Corvo caught on trim, guards were blind and bolts stuck in the air behind
    unseen walls, and blocking volumes (movement alone too) did both.
  - What moves meets the simplified collision (`BodySetup.AggGeom`: boxes, spheres, capsules, convex
    hulls), or the triangles where a mesh turns it off (`UseSimpleBoxCollision`), or nothing where it
    wants one and has none (1,649 meshes: a harp, posters, webs, water); shots, blades, sight and
    lights always meet the triangles, but for the sections left out of them (`EnableCollision`), so a
    railing's box no longer hides Corvo or stops a bolt between its bars.
  - Sight passes what is transparent for it (`m_bTransparentForVisionChecks`: 193 fence and grille
    meshes, 306 of the levels' own pieces, 51 kinds of door), meets props but the one in Corvo's
    hands, and of the usable things only the solid ones (`m_bShouldTraceAsWorldGeometry`: bins,
    lockers, chests).
  - The light on Corvo and on the characters is kept off by what casts shadows (`CastShadow`,
    `bUsePrecomputedShadows`), colliding or not, the unseen boxes about the interiors too.
  - Things the scripts move collide only where they say so (`bCollideActors`, off by default: 1,500
    interp actors), and a script's `SeqAct_ChangeCollision` now gives a thing its collision as well as
    takes it, by its kind (`BlockMovement`, `BlockGameplay`, `BlockNPCVision`...).
  - Collision for the characters alone (`bCollideOnlyWithNPCMovement`, 79 unseen walls) lets Corvo by,
    who before ran into them in the Tower, the Golden Cat and the streets; 25 of the Tower's return
    can't be climbed onto (`m_bRejectPlayerMantle`).
  - What a thing is made of, for steps and blows: its component's own surface (`PhysMaterialOverride`),
    its simplified collision's (`RB_BodySetup.PhysMaterial`), else its materials'.
- **What is translucent is drawn in the original's order** (`DisTranslucencySortPriority`): under the
  water, just under it, it and the rest, just over it (the Tower boats' foam, light rays), over it
  (every particle effect unless it says otherwise), over everything; by distance only
  within one. Before, distance alone told, and as a sheet of water's middle may be anywhere, it was
  drawn over the smoke and spray before it.
- **Dunwall Tower from near and far** (`ReplacementMassiveLOD`, `MassiveLODDistance`): the Tower's
  return has its 270 houses drawn as one plain mesh from 173 m on. Before, both were drawn at once,
  the plain one as a dark shell over the walls, windows and lamps.
- **Effects**: the original Cascade particle systems, placed in the levels and spawned by
  gameplay (explosions, immolation, springrazor shrapnel, Shadow Kill ash, muzzle flashes),
  drawn with their translated shaders.
  - The levels' play as far off as the level draws them (`CachedMaxDrawDistance`, which holds the cull
    distance volumes'; half of the 7,800 have none): the chimneys' smoke over the rooftops, the fires
    and mist down the river, the fireworks over the Boyles' party. Before, all of them ended 45 m from
    Corvo. Past that they move 30 times a second, and behind the view not at all.
  - An emitter's time is in seconds into its loop, as UE3's `EmitterTime`: the curves its rate, sizes
    and speeds follow (a severed limb's blood failing over 2.5 s, a muzzle's smoke thinning over 2) run
    their length. Before, a loop's share told, so every curve longer than a second stopped short in its
    first part and every shorter loop's ran on past its end.
  - Each loop waits first (`EmitterDelay`; the first alone with `bDelayFirstLoopOnly`), its wait and
    length drawn from their ranges (`bEmitterDelayUseRange`, `bEmitterDurationUseRange`), afresh for
    each with `bDurationRecalcEachLoop`: gusts, drips and sparks come now and then. Before, the first
    wait was the only one, and the drips came without a pause. A system may wait whole (`Delay`,
    `DelayLow`), a burst throw fewer (`CountLow`), an effect run slower (`CustomTimeDilation`).
  - One set off by the scripts plays from its start, one far along by the level (`WarmupTime`, up to
    20 s) starts so. Before, both were 2 s along: a puff, a blast or a splash the scripts set off was
    over before it showed. One put out lets what it has made live on, but for those told to take it with
    them (`bKillOnDeactivate`). Before, smoke and fire were gone in a frame.
    Told "Turn On" again, or by each key of a scene's toggle track, one plays afresh: a smoker's every
    puff, not the first alone. A track that says so (`TermInstAction` `ETTA_Off`: 573 in the maps)
    switches its effect or lamp off as its scene ends or is stopped. Before, only its keys did, and the
    279 whose last key is "On" were left on: seen in the slaughterhouse's yard, where a smoker's puffs
    now go out with his scene.
  - What rides on something the scenes move goes with it (`Emitter`'s `Base`: 279 of them: the boats'
    wakes and spray, the trains' sparks, the drawbridge's dust, the gulls about the menu's whaler), as
    do those the scenes move themselves. Before, they stayed where the level put them; and one carried
    (a cigarette's smoke) was drawn from there too, its particles as far off as it had been carried.
  - An effect's meshes take each particle's colour and alpha (`MeshEmitterVertexColor`, which UE3 gives
    a mesh particle's material: 217 of them read it, on every map): the lamps' halos and the cones of
    light under them, the watch towers' beams, Windblast's rings, Blink's swirls, Possession's tentacles,
    Dark Vision's sounds, the leaves. Before, all were drawn white and whole: a halo of a fifth was drawn
    five times as bright, and none faded.
  - One mesh is drawn with each of the materials its effects have for it. Before, by the last of them
    alone: 81 lamps' halos share one plane (`light_plane`), and on each map all of them shone with the
    colour of one.
  - An effect whose material another mesh has too draws its own mesh. Before, only the first mesh
    of each material was drawn: 183 of the effects' parts were never seen, among them the spring razor's
    blades, the guts, bones, skull and jaw left of a body the rats or a razor tore, what an arc pylon
    burns off, a broken bolt's halves, the bottles' shards and Windblast's wave over the ground.
  - Spray thrown from a half sphere or a cylinder (`Positive_Z`, `Negative_Z`..., `HeightAxis`,
    `SurfaceOnly`, `RadialVelocity`) keeps to its side; what may strike something does only after its
    time (`DelayAmount`), slows its spin (`DampingFactorRotation`) and may count the floors alone
    (`bOnlyVerticalNormalsDecrementCount`).
  - The scripts hide and show them (`SeqAct_ToggleHidden`), and a sublevel's effects and lights come
    and go with it. Before, every variant's burned at once: four laboratories' lamps in the endings.
- **Dialogue**: the original dialogue trees (the one-shot dialogue actors' and each
  character's, through its voice): Kismet inputs, the player approaching, lingering or
  talking to a character (their name over the HUD's "[F] Talk", `m_InteractionTexts[29]`; any
  character whose tree answers being used, out of a fight, whatever side it is on: before, only
  those not against Corvo could be talked to, so Rothwild, of the butchers, could never be
  questioned, his scripts asking whether he had seen Daud first, and The Knife of Dunwall's
  first mission stopped at "Question Bundry Rothwild") enter through the trees' hooks, whose
  story-flag, conversation-already-had, time-limit and branch nodes pick what is said (a
  character talked to answers from the one-shot it speaks for, `m_MeSpeaker`, when that has
  something to say, else from its own voice's tree: before, one with a voice never spoke its
  one-shot's words, and Samuel at the Hound Pits' dock gossiped instead of offering to set out,
  so no mission could be left from the hub. Its own tree answers only where the one-shot's walk
  gives way to it (`DisConv_TryFallbackTree`, 41 across the maps); a one-shot that answers but
  says nothing ends it, as roshan's r614/blink research found the hook search goes (0x00ca5150,
  0x00ca7b20). Before, any one-shot with nothing left to say handed over: the Hound Pits'
  servants and loyalists, their few in-turn remarks run out, went on in their voices' generic
  lines where the original leaves them quiet); lines
  are voiced from the speaker and subtitled, and conversations set
  their story flags and raise their Kismet outputs. Each sublevel's dialogue actors have their
  own trees: the sublevels' `PersistentLevel`s repeat each other's names
  (`L_Pub_FromPrison_Script` and `L_Pub_FromOvrsr_Script_Sleep` both hold a
  `DisDialogOneShot_1.DisDialogTree_OneShot_0`), and the cook kept only the first of a name, so
  the others had none. On the first arrival at the Hound Pits (`L_Pub_Day_P` from the prison)
  Samuel's welcome ("Welcome to the Hound Pits", which plays the boat's arrival and lifts the
  fade in) never ran and the screen stayed black; three of Lady Boyle's party's one-shots, one in
  the prison's sewers and the pub's at dusk and in the morning were silent too. A character's
  tree copied into several packages stays one tree, each copy's actors reaching it. A
  conversation's soiree
  (`DisConv_Soiree`) plays its matinee and holds the conversation until it ends, then goes on
  down its output 0; its output 1 is the editor's preview of the lines, played only with
  `m_UsePreviewBlurbsOnly` (which no shipped soiree sets), and a conversation that doesn't
  hold its speakers skips it, as roshan's r614/blink research decoded it. The player's answers in conversations
  (`DisConv_PlayerChoice`, 63 across the game: leaving the Hound Pits with Samuel, Piero's
  workshop, Slackjaw and Granny Rags, the Boyle sisters, the mask at the end) are offered like
  the scripts' choices, each option going on down its own branch (cooked flat, with jumps).
  A way within a conversation that ends at a reference to another (`DisConv_ConversationRef`,
  its first output naming a `DisConversation` of the tree) goes on as that conversation, with
  its own ways and holds (one broken off, or the next played once already, ends there; one the
  tree doesn't list is cooked too). Before, the cook took the reference for the end: in The
  Brigmore Witches' opening Daud's talk with Thomas stopped at "CompleteBriefingTask", so the
  briefing's scene ("I found Lizzy Stride...") and Thomas's word after never played, and "Is it
  time to go, sir?" never led to the choice to leave for Coldridge, so the mission could not be
  left. 97 conversations in 25 maps go on so (the Hound Pits' 23, Daud's estate and streets
  24). Maps cooked before are brought up to it by `dhtool patch-dialogs` from the level
  packages, each conversation only where its cooked steps are the new ones but for its ends.
  A conversation holds the player's view on its speaker or on a thing
  (`DisConv_PlayerLookAtSpeaker`, `DisConv_PlayerLookAtActor`, 225 conversations: Samuel,
  Piero, Sokolov and Callista at the Hound Pits, Granny Rags at her shrine, Slackjaw, Griff, the
  Boyle sisters, Thomas): the view turns to the speaker's head (`DHR_HEAD`), or to where the
  thing stands, over its `m_fBlendTime` (the class's 0.4 s), then with `m_bUseLookConstraints`
  stays within its `m_fMaxYawDelta` / `m_fMaxPitchDelta` of it (Sokolov's 50 and 5 degrees, the
  choice to wake in the Hound Pits' loft none at all) until `DisConv_PlayerStopLookAt`, its
  `m_fDuration` or the conversation's end; with `m_bUseZoom` the view narrows, eased in and out,
  till the head fills `m_fZoomPercentOnScreen` of the screen's height (our reading of the field:
  a head taken as 0.3 m across, a thing as 1 m; a distant speaker is drawn closer, a near one
  not). The cook passed these nodes by, and the view was free throughout.
  The labels conversations pass (a node's `m_Label`) are remembered by their speaker and by the
  player, kept in saves, and `DisConv_SeenDialogLabel` asks them (1 when remembered, as roshan's
  r614/blink research decoded it): Lady Boyle's guests take up their talk where Corvo broke it
  off ("Business Sucks", "Idle With Jack", the billiard room's), and once told a clue a guest
  doesn't tell it again. `DisConv_HasInventoryItemEquipped` asks what Corvo holds (the sword
  drawn, the left hand's pistol, crossbow, grenade or spring razor, by the original's classes),
  `DisConv_SpeakerHasTweaks` the speaker's pawn tweak and those it derives from (the one who set
  it off: Corvo's `Twk_Pawn_DefaultPlayer`, unless he possesses something; the first matching
  entry's way, else the last, as the research decoded the group branches) and
  `DisConv_IsSpeakerAvailable` whether the speaker is there and up. Before, each took its first
  way: no label was ever seen, so the guests started over each time, and the guards always
  spoke as to an unarmed man. `DisConv_SpeakerCombatStatus` asks how the speaker stands to a
  fight (`eDisConvCombatStatus`: 0 fighting or down, 1 searching or investigating, 2 fleeing, 3
  otherwise, as roshan's r614/blink research decoded it at 0x00caba70 and read the behaviours
  behind it), `DisConv_HasInventoryItem` whether the player has the thing or its class (the
  sword, the pistol and crossbow once given, his gear; 0x00cab690), and `DisConv_FactionBranch` /
  `DisConv_SpawnerBranch` the speaker's faction and the spawner it came from (the first matching
  entry, else "Everyone Else", 0x00cad560 / 0x00cad9d0), and `DisConv_CheckSpeakerRelationship` how
  the speaker takes the player (`m_CompareSpeaker`, the slots as roshan's r614/blink research
  bound them: 0 the speaker, 1 the one who set it off, 2 the player; `EDisConvRelationship`'s 0
  ally, 1 neutral, 2 enemy: hostile to Corvo, by faction or by what he did, else of his side or
  allied to it, else neutral; Rudshore Gate's and the Hound Pits assault's). Before, each took its first linked way:
  Daud's summoned assassins chattered on through a fight, their idle talk asked only of the calm
  ("otherwise"), and at the Boyle party's duel the second always had Corvo "select his weapon"
  and handed him a pistol, where with his own he is told "Be it noted that Lord Pendleton's
  representative has a pistol. You may proceed." and given its bullets. The characters' barks branch so too, a speaker's tweaks being its
  character's (`dhtool patch-barks DIR` takes a cooked map's barks again from its packages, where
  they differ from the cook's only by these branches).
  Within a conversation its own branch nodes pick the way as it reaches them: by a story flag
  (`DisConv_CheckStoryFlag`), a conversation had (`DisConv_ConversationFired`,
  `DisConv_HadConversation`), at random or in turn (below); they used to take their first way
  every time. In a tree or a conversation, a task's state (`DisConv_CheckTaskState`: inactive,
  active, completed or failed) and an objective completed or had (`DisConv_IsObjectiveComplete`,
  `DisConv_HasObjective`) pick theirs too: Havelock no longer sends Corvo to bed before the
  task is his. So do the speaker's suspicion (`DisConv_CheckSpeakerSuspicionLevel`), its story
  group (`DisConv_SpeakerInStoryGroup`) and whether it is possessed (`DisConv_IsPossessed`);
  checked on the one who set a hook off, that is Corvo, or what he possesses (in a rat, a rat). Random and in-turn branches, in a tree's graph as within a conversation, follow the
  original's rules (roshan's r614/blink research decoded them): `DisConv_RandomBranch` picks
  by its `m_Branches` percentages (50/50 by the class) and, keeping unique, not the output it
  picked last if another is near as likely; `DisConv_SequentialBranch` goes through its outputs
  in turn and stays on the last unless `m_bLooping`; `DisConv_RandomSequentialBranch` goes
  through them in a shuffled order, then takes its "Depleted" output unless looping. Turns are
  each speaker's own unless `m_bApplyGlobally` (the shuffled one's are, by the class), and a
  tree's branch keeps its pick only when the way leads to a conversation, as the original
  commits it only when one starts.
  A conversation breaks off when its speaker is killed or knocked out, turns to fighting or
  fleeing, or, unless the conversation holds it (`m_bIsBlocking` without
  `m_bStopBlockingForAINotice`), goes to look into something. Its "Interrupted" way then runs to
  its first line, which plays out (a speaker down says nothing). The scene it was playing (a matinee
  step: 688 of them) breaks off with it, as it does when the player walks away or a conversation that
  ranks above it takes its speakers (0x00CA9640), but for those told not to
  (`m_bShouldNotBeInterruptedByDialog`). Before, the scene played on without it: in Timsh's streets
  the two thugs on the roof kept to their first scene as the one where they turn on Daud began. One
  that wants the player near
  (`m_bPlayerMustBeNear`, `m_fPlayerNearRadius`, 5 m by the class) doesn't start farther off, and
  once a conversation, unless it holds the player (`m_bIsBlocking_Player`), the player walking
  away takes its "Player Walked Away" way, or breaks it off. One marked
  `m_bNotWhenPlayerIsInCombat` doesn't start while Corvo fights. Talk begun by the scripts or by the
  player (the hooks of the `GameplayImportant` fire group, 0x00C8D820) that doesn't hold its speakers
  goes on as one of them turns to fight, unless it is told to stop (`m_bAlwaysInterruptForCombat`: 93
  conversations; 0x00CA4DE0). Before, a fight ended all talk alike. A conversation playing its own
  scene (a matinee step) isn't broken off by its speaker going down in it: The Brigmore Witches'
  opening ("IntroLow") puts its speaking assassin to sleep as Corvo walks in, and before, the
  conversation broke off there, its "IntroFinishedLow" never came, and the fight with Corvo never
  began.
  The approach hooks (`DisConv_Hook_Distance`: `DDH_PLAYER_APPROACHES` and its `_RADIAL` form,
  which used to go unheard) fire their close, medium or far way as the player comes within
  its distance of the speaker (2, 5 and 10 m by the class; the Hound Pits' 4 m), once until
  they draw back; the loiter hooks (`DisConv_Hook_PlayerLoiter`) fire once the player has
  stayed within 6 m for 5-7 s, rolled anew each time, and the look-at hooks
  (`DisConv_Hook_PlayerLookAt`, `DDH_PLAYER_LOOKAT` and `_RADIAL`: Granny Rags' in the sewers,
  the Flooded District's gate) once the player, within the hook's `m_fLookAtRadius` of a
  speaker across the ground, has kept one of its `m_LookAtTargets` within its angle of the view
  (the nearest the view's line counting) for its time, as roshan's r614/blink research decoded
  them. A target named by more than one actor (the sublevels repeat names) is the one of that
  name nearest the eye; before, the first in the map was taken, wherever it stood.
  The trees' story-flag and conversation-had nodes give their negative output first (a flag
  unset, a conversation not yet had). A one-shot dialogue actor's lines are said by the
  character its speaker is attached to (`m_MeSpeaker.m_pAttachedActor`, a spawner: Havelock,
  Lydia, Wallace), voiced from them and subtitled, and its hooks measure the
  player's distance to its characters (`m_OtherSpeakers` too). One-shot dialogue actors are
  also spoken for by the characters the scripts name with them (`DisSeqAct_DialogInputs`
  Target): talking to the
  Empress runs her one-shot's "player used" hook, and a tree's remote nodes raise the
  speaker's dialogue outputs first (her "Give_Letter").
- **Scene animations**: a matinee group's own animation sets (`GroupAnimSets`: the
  Empress dying in Corvo's arms, Emily's hug, the Hound Pits' scenes) are added to the
  characters it binds, as UE3 adds them to the pawn (one bound through a named variable, by
  the variable it names; one the scripts bind only as it spawns, by its group's stage mark's
  spawner: before, Lizzy Stride's pillory scenes, `DLC07_Female_SC_Prison_as`, never reached
  her type, so in Coldridge she stood in her bind pose in front of the pillory instead of
  slumped in it; one bound through a named variable the scripts fill only from a spawned
  event's instigator, by that event's spawner: the Kennels' sick hound, so it sleeps through
  its scene, `WolfHound_SC_Overseer`'s `Sleep`, instead of standing; and a type's other heads,
  the same character with another face, take the sets its scenes add: in Draper's Ward's
  sewers one of the two crouching ambush witches lacked `Witch_Crouch_Loop`); the player
  group's go to Corvo's arms,
  which play its keys while the scene runs. Characters change dress on the scripts' word
  (`DisSeqAct_NPCSetMaterials`: the Boyle sisters' red, black and white, by material slot).
  A clip of a set keying only part of the body (fewer than nine tenths of the fullest set's
  bones: Emily's `NPC_Emily_Postures_as`, 19 of 76, hips, legs, spine and head) plays over the
  whole-body clip before it, the joints it leaves keeping that one's pose, as a clip on the
  original's `MatineeStackNode` does; before, they fell to the bind pose, and Emily stood in a
  T-pose as Corvo gave the Empress the letter.
  The stack now holds every track at once. A character's animation tracks all play on that
  node (`SlotName` `MatineeStackNode`, titled Posture, Gesture, Gesture2...), so the other
  tracks' clips keying part of the body are laid over the scene's main clip in their tracks'
  order, each on the joints it keys, holding its last frame past its end as a track's key
  does. Before, only the clip started last showed: the Outsider at his shrines lost his crossed
  arms each time his head bobbed (`Outsider_Gesture_ArmsCrossed` under `Gesture_HeadBob_*`, over
  `Empty_Float_Low`), and Sokolov in The Knife of Dunwall's opening dropped his hand from his
  chest as his other arm moved. `DH_MATINEE_LOG` logs the clips stacked.
  Each track shows as strongly as its own curve has it (its `FloatTrack`, the channel's weight,
  as roshan's r614/blink research found; `KTrack::AnimWeight`), over the tracks before it and,
  beneath them all, the character standing: a posture comes up over a quarter of a second, a
  gesture rises over it and sinks away again, and where no track keys the legs the character
  stands on its own. Before, the curves were passed by: the clip started last always
  showed whole, gestures snapped on and off, and clips the scene had faded out went on
  playing. 2,534 of the maps' 4,349 scenes carry such curves (`dhtool patch-matinees` gives
  them to cooked maps). The sounds the stacked clips' notifies make are heard too (a
  lighter's click). The Empress reads Corvo's letter, lowers it, bows her head and turns at "Wait,
  where are the guards?".
  A character whose sets have no standing or walking of their own (The Brigmore Witches'
  Outsider, `DLC07_Pwn_Outsider`: `Npc_Outsider_empty_as` holds only his floats,
  `Empty_Float_Low` and `Empty_Float_1M`, beside his gestures) is now animated all the same,
  floating until his scene takes him. Before, he was given no animation at all, so his shrines'
  scenes (`SeqAct_Interp` on `TheOutsider`) could not move him: picking up a rune in Draper's
  Ward's sewers, he stood in his bind pose on the shrine as he spoke.
  A character a scene plays is posed while within 80 m of Corvo, as the others are. Before, one
  the scene took while it stood frozen far off (the characters stop posing beyond 80 m) stayed
  frozen, since a scene's characters are left out of the usual animation: walking up to the
  party at Lady Boyle's, Lord Shaw and the guests at their scenes (`Posture_IdleLeft` with
  `Gesture_ArmCrossed`) stood in T-poses, and so did the scenes' people in most levels.
  The postures themselves now cook too: a clip with fewer joints than its set has tracks
  (`Npc_EliteGuard_Postures_as`: 18 of 19) was
  thrown out, though the joints it leaves keep the pose below, as roshan's r614/blink research
  found. The posture sets of the guards, the women, the weepers and the packs' characters
  lost such clips, so in 28 maps the scenes' standing and talking postures
  (`Posture_IdleLeft`, `_TalkCenter`, `_WallBack`...: 83 of the 120 clips scenes asked for and
  their characters lacked) did not play. With these and the bindings above, 10 remain in the
  whole campaign and both packs (`DH_MISSING_CLIP_LOG`), all clips the shipped sets don't hold
  (the packs' thugs' `DLC06_Npc_CityGuard_Postures` has 5 of its 24 postures, the witches have
  no `Posture_WallRight`): their characters keep their own stance under the scene's gestures.
  Such a clip is now also put on the bones it was made for. A set's track list
  (`TrackBoneNames`) grew as clips with more bones were added, the new ones at its end; a clip
  from before has the first of the list only, laid out in the skeleton's order. The guards'
  postures lack `root0_jnt`, `Posture_Crouch` `Torso_jnt` too, the packs' guards' 84 face clips
  their root, Corvo's bare-handed walk, run, sprint, jump and crouch his two `sleeve` bones.
  (Checked against the characters' standing clips: 0 degrees apart so, 10 to 12 a bone before.)
  A scene's clip whose root bone moves takes its character with it, as its track's
  `m_MatineeRootMotionMode` says (`MRMM_Translate`; `KTrack::AnimRoot`): up to the railing to lean
  on it and back off it (`Empty_Distraction_Railing_In` 0.5 m), to the wall
  (`Empty_Distraction_Piss_In` 0.76 m), about and against the rail
  (`Empty_Distraction_Railing_Back_In` 0.59 m and 180 degrees), Morgan Pendleton 3.4 m and a quarter
  turn from his steam bath at Corvo (`Morgan_SC_Brothel_SteamAttack`). Elsewhere the root's path
  moves his body about where he stands (`Posture_WallBack` leans 0.18 m back to the wall,
  `SC_boat_Out` steps 2.2 m out of the boat). Before, the root bone kept still in every scene: they
  leaned on railings half a metre short of them, and turned about by a snap as the next clip began.
  A clip's sounds are as loud and as high as its notifies have them (`AnimNotify_AkEvent`'s
  `VolumeMultiplier` and `PitchMultiplier`: the event's own game parameters `<event>v` and
  `<event>p`, which the banks' curves turn into volume and pitch), Corvo's too: a sleeve's rustle at
  0.3 as he shifts his grip, a blade's whoosh at 0.14. Before, all played full and at one pitch; 54
  of the clips' 456 events have such curves. (`dhtool patch-anims` gives both to cooked clips.)
  Before, the missing bones were taken for the skeleton's last ones, so each bone after the
  first missing one played its neighbour's keys: a smoking thug's head hung upside down with
  his legs in the air (`head_jnt` turned as the left thigh), and Corvo's left arm and fingers
  were each a joint off as he walked with nothing in his hands. 37 of the game's sets hold such
  clips (`dhtool animfit` lists them); `dhtool patch-anims DIR` puts cooked ones right (383
  clips of 19 files).
  A scene's player group with a stage mark (`InterpGroupPlayer.m_StageMarkGroup`) blends Corvo
  onto it as it starts, facing its way, over `m_fTimeToBlendToStageMark` (0.2 s), and holds him
  there while it plays (`StatePlayerMasterSoiree`: movement disabled); one that carries him (a
  boat's) places him itself. Before, he stayed and walked wherever he was: the letter was
  handed over from behind the Empress.
  A carrier or a stage mark based on a moving actor (its `Base`, cooked as the mover's
  `riders`) now goes with it, and takes Corvo along. The lighthouse's lift (`LghC_ElevatorRises`)
  carries him up the shaft in its `Faketeleport` group's hold. Before, the lift rose without him;
  he was left at the foot of the shaft, and the fall volume the lift's arrival turns on ended the
  game with "You fell to your death". The choke's line no longer shows while the scripts
  forbid the chokehold (`DisSeqAct_ToggleChoke`: the Tower's prologue).
  Stretched scene keys play as `InterpTrackStretchAnimControl` lays them out (0x00905740, as
  roshan's r614/blink research decoded it; `KTrack::AnimStretch`, scene version 159): the
  sequence's soiree markers (`AnimNotify_SoireeLoop`, `End`, ...) moved by the key's
  `SoireeOffsets`, the span up to the End marker looped as many whole times as the key holds
  it, the rest stretched, nothing past the key's end (`AnimEndOffset`). Before, a key played
  its sequence once and held its last frame: Corvo's "last words" hold (a 2.7 s loop held for
  13 s) froze, and the letter's bow kept his view at the Empress's waist through the scenes after
  it. A scene's sections (`InterpTrackSoireeControl`'s keys, their properties'
  `m_SoireeControlType`, `m_BreakMode`, `m_LoopCount`; `KTrack::PinModes`, scene version 160)
  hold it: the section loops (or, `ESCT_Pause`, holds at its start) until the scripts pull its
  pin (the `SCT_<pin>` input), let go at once (`ESBM_BreakImmediately`) or at its loop's end,
  or until it has looped its own count, or it breaks off (see What breaks off a scene, above).
  Before, every scene played
  straight through: Coldridge's pillory scene ended at once, its "Released" put Lizzy Stride to
  sleep with a 1000-point `DisDamageType_InstantSleep` hit that killed her, and the mission was
  lost at the start. A scripted hit of that type now puts its target to sleep, unharmed.
  A key at a held section's very end belongs to what follows once it is let go, not to its loop:
  the Prison's helper (`Prisoner Help`, whose crouched loop ends on `You're out! Good for you.`
  `Cut some throats!`) no longer says it every 3 s from the moment Corvo wakes in his cell.
  When his own scene lets him go he stands where it left his eye, on the floor below it, if he fits
  there; else, if its mark left him half inside something, on the lowest floor within a step about
  him (our reading of the soiree state's exit). Before, the Prison's waking on the cot (its mark
  on the cot) left him half in it, his eye half a metre high, rising slowly out of it.
  Of a group's several animation tracks the key started last that still plays is the one
  played (the cough over the long clip, the accusation's start between its other keys). While a
  scene plays his full-body keys the view is its camera bone's, whole, cinematic mode or not
  (held by Daud's assassin, thrown down, the Empress dying in his arms). A teleported character
  is turned to its destination's facing too (the scripts' `SeqAct_Teleport` set its heading, not
  its pose: the Empress's death had played turned 80 degrees from Corvo's arms). Corvo kept on his
  scene's mark through the scripts' teleport of him as it begins. An actor that is no character
  is moved too, kept in saves: a trigger's touch volume, its use prompt and its line-of-sight
  event go where it was sent. Brigmore's gallery painting is lit through a trigger moved there
  from Delilah's studio once the lantern is taken. Before, only characters and Corvo moved: the
  trigger stayed in the studio and the painting could not be lit.
  A character bound with animation keys by two scenes at once plays the one started last, as
  the latest group instance registered with the pawn takes its stack. Before, both restarted
  their clips every frame: the Empress stood frozen in the first second of her death while the
  assassination's scene and the one before it both held her.
- **Animated props**: skeletal level actors that matinees animate (the Tower's gangway
  lowering as the boat docks, machinery, doors in the Hound Pits; 29 maps) are cooked as
  animated types from their mesh and the scene group's `GroupAnimSets`, and play on the
  matinee's clock.
- **Posed props**: a skeletal level actor whose component holds an animation's frame
  (`Animations`: an AnimNodeSequence at its time) is cooked in that pose, mesh and physics
  bodies: the Tower's lowered gangway was a 4 m wall at its reference pose, and Corvo fell
  into the waterlock.
- **Props that play of themselves**: a skeletal level actor whose `Animations` node is set
  playing (`AnimNodeSequence.bPlaying`, `bLooping`, at its `Rate`) now plays that clip from the
  start, looping from a random phase, as the engine ticks it: Draper's Ward's mill looms
  (`LoomMachine_Loop`, 12 of them), and the pendulum clocks ticking (`Clock_TickAnim`) in the
  Tower, on the Kaldwin Bridge, in Boyle's mansion, Galvani's house, the Lighthouse and two
  Trials (31 actors in 9 maps).
  Before, only the props a scene drives were animated; these held still in their first frame
  or their reference pose.
- **The keyboard mapping lists the original's 36 actions** (`Settings.int`'s `PSI_GBA_*`, in its
  order, with `DefaultInput.ini`'s `m_PCBindings` as the defaults). Before, it had 17, and the
  sword, the left hand, the quick-access wheel, the shortcuts and the shortcut stepping were
  fixed to their buttons.
  - Sword Attack, Power/Gadget and the Quick-access Wheel are on the mouse's left, right and
    middle buttons. Next and Previous Shortcut Item are on the wheel's turn. Shortcut 1 to 10
    are on the number keys. The journal's own tabs (Notes, Powers Menu, Bone Charms Menu,
    Inventory: `Dis_OpenJournalTab 1`..`4`) are bound to nothing, as the original ships them.
  - Any of them can be rebound to a key, a mouse button (the left, right, middle and the two
    thumb buttons) or the wheel's turn either way. A binding taken from another action gives it
    the old one, as before. They read as the original names them ("Left Mouse Button", "Mouse
    Scroll Up"), in the mapping and in the prompts.
  - A journal tab's key opens the journal on its tab, turns to it if the journal is open, or
    puts the journal away if it is already on it (that last is our reading).
  - The game reads each action once a frame, from its binding and from the pad's control
    scheme. Before, a rebound sword or left hand still answered only the mouse.
  - Script: `bind ACT INPUT` rebinds an action for the run (`bind Primary KeyG`).
- **Scenes that start part way in** (`SeqAct_Interp`'s `bForceStartPos`) begin at their
  `ForceStartPosition` when played from rest, jumping over what comes before, as
  `USeqAct_Interp::Play` does. Those without a position (most of them: movers in Rothwild, the
  bridge, Coldridge) now always play from their start rather than from where they last stopped.
  The Brigmore ending's last stroke (`L_DLC07_Endgame_P`'s `SeqAct_Interp_1`) starts 5.25 s in.
  Before, it played its first 5 seconds of lead-in too, and the trials' timed scenes (the
  race's at 16 s) started from 0.
  The 2,081 scenes with `bRewindOnPlay` (the characters' idle and distraction scenes, most of
  them) start over when played from rest, rather than going on from where they were stopped.
  The 73 that also have `bRewindIfAlreadyPlaying` start over when played while playing.
  `PlayRate` is no longer raised to 0.01 at least (Coldridge's slow light is 0.008).
- **A scene's camera shows neither the HUD nor his arms.** While a director's cut has the
  view, the gauges, the crosshair, the dock and Corvo's hands and weapons are put away, as a
  shot through a camera actor has none of them. The scene's subtitles stay; only the screens
  over the game cover those. Before, the epilogue's tableaux (`L_Out_P`'s `Scene1_Cam` and the
  rest, played without the scripts' cinematic mode) showed his health and mana, his blade and
  his outstretched hand over the Outsider's last words.
- **Movement tracks in the world's frame**: a move track whose first key lies within 8 m of its
  actor follows its keys where they are (`InterpTrackMove`'s `MoveFrame` at its default,
  `IMF_World`, which the cook doesn't see stored and so marked relative); one further off is
  relative to where its actor stands (the Tower's boat lowered from its dock). Our reading of the
  data: Kingsparrow's arrival has the same keys in both chaos versions with Samuel's boat placed a
  little differently in each, 3 to 5 m and 18 degrees from its first key. Before, the boat's
  course was turned about that offset and ran 20 m off it into the island's rocks, where Corvo
  and Samuel stood black in the rocks' unlit light samples; now it comes in to the pier.
- **Scenes**: matinees move, show, hide and switch actors, cut cameras, fade, play the
  characters' animations and lines, and walk them to their marks (`InterpTrackLocomotion`, at
  the key's gait), turn them to face one another (`InterpTrackFaceTo`) and turn their heads to
  what they look at (`InterpTrackLookAt`), and hand them props (`InterpTrackAttachment`: a
  glass or cigarette rides the character's bone, smoke rides the cigarette, passengers ride
  the boat). What a prop is held on may be a socket of the character's mesh (`RightHandWpn`,
  `LeftHandWpn`, `Puke_Spit`: 1,375 of the maps' 1,737 attachments, near all of those to hands), its place on
  the bone kept. Before, only bones were known and a prop held on a socket stayed where the level
  had it, mostly out of sight: the Empress read a letter that wasn't there, nobody smoked,
  drank, swept or dusted with anything in hand, and the Tower guard who carries a whale oil tank up to
  the second floor's receptacle walked there empty-handed.
  The rest of what a scene's tracks do now cooks and plays:
  - How far Corvo may look (`DisInterpTrackAllowPlayerLook`, 124 scenes: yaw and pitch, each
    way from the way the scene faces him): 20 degrees at the Empress's greeting, all round on
    the boat to the Tower, not at all as the letter is read out. One looking past the limits as they
    close is brought back within them. Before, he could turn his back on any of them. On
    a boat he now also turns with it.
  - What a character has in hand (`InterpTrackAIControl`, 47 scenes: `m_DesiredPrimaryItem`,
    `m_DesiredSecondaryItem`), its sword or its pistol drawn or put away, and whom it fires at
    (`Self`: Martin).
  - Materials (`InterpTrackFloatMaterialParam` and its vector kind, 26 scenes: Brigmore's
    painted void, Kingsparrow's storm), a fog's colour (`InterpTrackColorProp`: the sewers as Granny Rags'
    lair opens), sound parameters (`InterpTrackAkRTPC`) and slow motion (`InterpTrackSlomo`: The
    Brigmore Witches' opening, to a quarter over 1.5 s).
  - Moves split by axis (`InterpTrackMoveAxis`), which had left their actor still.
  A camera carried so shoots from where its carrier's bone has it: the Outsider's
  dream's shots come from its stand-in Corvo's `Camera_Socket`, looking up at the floating
  Outsider and down at the burning mark as his head turns (before, the shot stayed where the
  camera was placed, level with the Outsider's waist). The foreground group (the arms and what
  they hold; the Outsider, put there by `DisSeqAct_OutsiderConfig`) is drawn into the nearest
  tenth of the depths, not the nearest thousandth: there its own surfaces lay too few depths
  apart, and the Outsider's teeth and eyes showed through his lips and lids in torn patches.
  Moves relative to an actor's start begin from where it stands (the Tower's
  boat is lowered from the dock, crosses the river and rises in the waterlock), and animated
  actors collide as their physics assets do (the boat's hull). A character speaking to Corvo looks at him, and a
  speaking character's face plays its line's FaceFX animation (below); lines without one move
  the jaw with their loudness (envelopes cooked by `cook-audio` into `audio/envelopes.bin`).
- **The Outsider's dream's tutorial steps**: the scripts put Corvo's things away
  (`DisSeqAct_BackupAndClearInventory`: all but his coins, with his upgrades) and give them
  back (`DisSeqAct_RestoreInventoryFromBackup`: "Out (Instant)", then "Finished (After Unequip)",
  or "No Backup Found" when nothing was put away; before, only the first came, and what the
  scripts do once the gear is back never happened: the Flooded District's refinery, the
  Brigmore Witches' opening, where Daud's gear left him in a cinematic for good), open the journal on its powers page after the rune (`DisSeqAct_OpenJournal`) and go on
  once it has been seen and closed (`DisSeqEvent_JournalViewed`), wait on his mana
  (`DisSeqEvent_PlayerManaThreshold`) and hide the whole HUD (`SeqAct_ToggleHUD`). A power used
  (and one put in hand: `DisSeqEvent_PowerEquipped`) sets off `DisSeqEvent_PowerUsed`'s output for that power at its level ("Blink 1",
  "Windblast 2"); before, every power set off its first, "DarkVision 1", which nearly no
  script listens to: the dream's Blink line never went away, and the scripts awaiting a Bend
  Time in Daud's base, a Wind Blast in the Flooded streets or a swarm in the refinery never
  heard of it. Objectives
  coming up raise `DisSeqEvent_TaskActivated` (the Bridge's markers), rat bites
  `DisSeqEvent_AttackedByRats`, blown-up tanks the battery's `Destroyed`. Characters beg on
  their knees or panic when the scripts say so (`DisSeqAct_AIDoSimpleBehaviors`: the
  original `Empty_Beg_Kneeling_*` clips), and the scripts put things in pockets for Corvo to
  steal (`DisSeqAct_SpawnStealable`: the Flooded District's elixir pouches, Granny Rags' sewer
  key).
- **The golden rim**: what Corvo can use, in reach and looked at (a pickup, a lever, a valve),
  is drawn over with the interactables' highlight material. A pickup is in focus with
  the crosshair on it (its meshes' bounds, a few centimetres more for the small ones) within
  reach, and not behind a wall, as the original traces the crosshair against the item (U-112 in
  roshan's r614/blink research); before, anything within 35 degrees of the view was, so the bread
  on a shelf was eaten looking at the wall beside it, and things were taken through cupboards.
  (`vfx_interactivity.interactivity_INST`, `golden_focus_PMAT`'s fresnel glow with the
  instance's colour, power and visibility; its shader map has no vertex shader to pair the
  original pixel shader with, so `highlight.wgsl` does its math), as the original's highlight
  meshes are; the level scripts highlight things of their own
  (`DisSeqAct_Highlight`). Doors aren't rimmed, nor the scripts' own doors (those out to other
  maps, Lady Boyle's back door; usable objects with a door's mesh, the textile mill's): an
  interactable is drawn so only when its
  interactable tweak names a highlight material (`m_HighLightMaterial`, none by
  `DisTweaks_InteractableInterface`'s default, as roshan's r614/blink research read it; the
  pickups', keys' and usable objects' do), and the doors' isn't cooked, so this is our reading.
  Before, a focused door was rimmed, and one swung open and seen edge on turned a solid, glaring
  yellow (the Hound Pits' and the Lighthouse's metal doors).
- **The Hound Pits remember**: what Corvo takes there stays taken on his later visits (the
  hub's level state, `DisSeqAct_SaveLevelState`): its pickups by actor and place across the
  hub's map variants, kept in the campaign and in saves.
- **Back in a kept map, Corvo comes free**: the map's start-up scripts still run before its kept
  state goes back, but a scene they began (`SeqAct_ToggleCinematicMode`) ends as the state
  returns, and the map's "State Restored" scripts may begin one again. Corvo comes as he left the
  last map. The Draper's Ward mill's Assassin sublevel turns the scene on as it loads, for the
  assassin's greeting that ends it. Before, coming back from the sewers with no greeting to come,
  Corvo stood frozen with the HUD gone, and saving was barred until Nurse Trimble spoke.
- **A load keeps the save's random picks**: the map's start-up scripts still run before a save's
  (or a kept map's) state goes back, but what they destroy, hide and teleport meanwhile is not done
  to the world, and what the scripts had destroyed (`SeqAct_Destroy`, kept in saves) is destroyed
  again. A save lists only what differs from the map as built. Coldridge picks one of four cells at
  random (`SeqAct_RandomSwitch`) and destroys the other three release levers. Before, a load picked
  again and destroyed its own three as well: the save's lever could be gone, and the mission could
  not be finished.
- **Only its own speaker silences a one-shot dialogue**: a conversation of a `DisDialogOneShot` is
  refused while the character speaking for it (`m_MeSpeaker`) is down, not another it is attached to
  (`m_OtherSpeakers`: 237 of the maps' 478 have some); any of them falling while it runs still breaks
  it off. Before, one guard knocked out in the Timsh streets kept Billie Lurk from offering the way
  out, and the mission could not be finished.
- **A shared tree's outputs are heard**: a `DisSeqEvent_DialogOutputs` on a dialogue tree
  (`m_pDialogTree`, with no dialogue actor its originator: 25 in 10 maps) fires when whoever speaks
  the tree comes to that output, the speaker its `Instigator`. Before, only a dialogue actor's own
  outputs were heard. In high chaos Daud's assassin never took his orders ("ReadyToRecieveOrders"), so
  The Knife of Dunwall could not be finished past the Overseers' attack and Billie Lurk never fought;
  the butchers' "RespawnOrdersGiven", Coldridge's "Cell Notice High Alert" and "ControlDialogDone" and
  the Lighthouse guards' "GenericConvoStarted" did nothing either.
- **Characters talk to each other**: a bark whose graph leads to a conversation has it, with the
  character who set it off. Two city guards on their rounds coming within 5 m of each other
  (`DDH_PATROL_MISC_GROUP`, a `DisConv_Hook_SuspicionDist`: 20 m for some voices) say one of their
  seventeen exchanges in shuffled turn ("Still crying about that dice game?" "Shut up."), once a
  minute at most; the elite guards, the thugs, the butchers, the witches, the aristocrats and the
  citizens have theirs (`GuardsPassingEachOther` and its like). The one passed must speak the tree
  the conversation names (`DisConv_InitiatorSpeaker.m_pInitiatorDialogTree`), and neither may be
  down or talking already. The friend and neutral approach hooks (`DDH_FRIEND_APPROACHES`,
  `DDH_NEUTRAL_APPROACHES`) are asked of anyone coming near, not only of someone Corvo is in: the
  Lighthouse's guards go through their seven talks one at a time, 20 s apart, with Corvo within 17 m
  (one not to be had yet is asked for again: our reading). A conversation that holds its speakers
  (`m_bIsBlocking`: `DisBehaviorBlockingDialog`) has them stand and face each other, and they look
  at each other, not at Corvo. Before, the walk ended where a graph came to a conversation, and none
  of this was ever heard. A conversation's steps were cut off at 200 as well, and eleven of the city
  guards' seventeen exchanges with them.
- **A level's own voices**: 324 of the spawners in 18 maps give what they make a voice of the level's
  own (`m_pDialogVoiceData`): the Golden Cat's guards and courtesans, Coldridge's guards of both
  games, Timsh's household, the Mystery Man's guests, the Lighthouse's armies. Its tree is asked
  before the character's everyday one, which answers only where the first lacks the hook or its walk
  gives way (`DisConv_TryFallbackTree`), as roshan's r614/blink research read the order of a
  character's trees (0x00ca5670), and the everyday voice is the same actor's
  (`m_pMatchedGenericVoice`). Before, none was cooked. In The Brigmore Witches' Coldridge a guard who
  sees the disguised Daud do magic, or carry a body, now finds the Overseer weird ("Overseer is
  Weird": the alarm rung, the prison turned on him), and tells him off for loitering ("The Abbey
  didn't send you to loiter, Overseer.").
- **A bark's graph acts on the scripts**: on its way to a line it raises its tree's outputs
  (`DisConv_KismetActivateRemoteEvent`), sets story flags, and asks whether a conversation was had and
  how dark the city is. Pushed a second time, Slackjaw's thugs turn on Corvo
  ("ThugsSecondPush"). A time limit is 30 s where unset and shared by all who speak the tree
  (`m_bApplyGlobally`, but for 19), and counts only once something is said; before, it was none and
  each speaker's own.
- **A conversation asks whether its speakers are free**: it starts with none of them as it can't
  have them (`DisConv_MeSpeaker`, `DisConv_OneShotSpeaker`: `m_bNotWhileInCombat` 164,
  `m_bNotWhileFearful` 129, `m_bNotWhileSuspicious` 11), and takes one from another conversation only
  if it ranks higher (`m_Priority`: low, medium, high, not to be interrupted), which then ends, as
  roshan's r614/blink research decoded the speakers' availability (0x00C9D1F0). One that asks for it
  (`m_bMakeOtherDialogQuiet`, 290) quiets all other talk from wherever it is heard, not only close
  by. Before, a script's next line cut off whatever its speaker was in the middle of saying, a
  character spoke in two conversations at once, and a man fighting for his life chatted.
- **Each line from who says it**: a conversation's lines are said by the speaker its slot names
  (`DisConversation.m_Speakers`: the tree's own, the one who set it off, the player, or a one-shot's
  `m_OtherSpeakers` by `m_iOneShotSpeaker`), from where that one stands, its mouth moving, in its
  own voice's recording. Before, the second speaker's lines of the staged conversations (594) came
  from the dialogue actor's place with no one speaking them, and every guard of a shared tree spoke
  in its first voice. `dhtool patch-dialogs DIR --force` and `dhtool patch-barks DIR --force` bring
  cooked maps up to all of these.
- **Someone sees Corvo help himself** (`DisConv_Hook_WitnessedInteraction`, five in four maps): who
  sees him take or use one of the things its hook names (`m_AssociatedActors`) answers it. Granny
  Rags seals her door and attacks as he takes her painting before her eyes in the sewers ("Oh no you
  don't! I'll kill you and cook you and eat your heart for breakfast!"); Lady Boyle's guests have a
  word for him ("Go ahead, help yourself! I take everything I can carry. They'll never miss it.",
  "I'm watching you!"); the slaughterhouse's gate has its witness to the time card lifted. Before,
  nobody minded.
- **The scripts can't hurt the dead**: `SeqAct_ModifyHealth` tells a character's damage events only
  while it has health left (as UE3's `Pawn.TakeDamage`). Billie Lurk's end in high chaos is dealt by
  her own damage event, which before set itself off some ten thousand times in a frame.
- **What the scripts keep alive, their own blows do too**: a minimum the scripts set
  (`DisSeqAct_LimitPawnMinHealth`) holds from the moment they set it. The Overseers' back yard, their
  kennel and Dunwall Tower on his return each have a hound asleep that is kept from dying and then
  hurt for more than it has. Before, the limit was a frame behind the blow, and all three lay dead
  from the start.
- **Spawns are told after the start-up**: the scripts' queued work is done before
  `DisSeqEvent_Spawned` is raised. Before, the prisoner's `SeqAct_Teleport` ran before her cell was
  picked, and she stayed at her spawner whichever cell it was.
- **Level streaming**: sublevels the scripts stream (`LevelStreamingKismet`: the Hound Pits'
  scripts for each return from a mission, high-chaos variants, the ending's set dressing) stay
  out (scripts asleep, characters, props, pickups, water and blocking volumes absent) until
  the campaign's map change names them (`InitiallyLoadedSecondaryLevelNames`) or a streaming
  op loads them.
- **Campaign**: the original persistent level's scripts (`DishonoredGameFull_P`) run alongside
  every map, as in the original: the maps' `ChangeLvl_*` events lead to the mission statistics
  screens (each mission's rows, story outcomes and illustration), chapter notes, story flags
  and the map change, where the chaos level picks the high or low chaos version of a mission
  and the story flags pick the ending. Save games keep it all.
  The objectives given and their tasks' states go on from map to map with the story flags (the
  next map's scripts set where their markers point): a mission's later maps take up its objectives
  without giving them again (Kaldwin's Bridge's second part has "Abduct Sokolov" only behind a
  debug console event; the Hound Pits give it before the bridge), and one given again raises no
  second "New Objective". Before, each map started with none: from the bridge's second part on,
  the main objective, its tasks and markers were gone.

- **Faces (FaceFX)**: the dialogue data's `FaceFXAnimSet`s and the heads' `FaceFXAsset`s
  are decoded (FaceFX archive 1731: the lines' curves by target — `open`, `W`, `PBM`, `wide`,
  tongue, head orientation, gaze, blinks — keyed by the voice event's id; each character's
  compiled face graph, its nodes summing their inputs through link functions, and the face
  bones' deltas per bone-pose node) into `cache/facefx/<map>.json`. A spoken line's curves run
  through the speaker's graph and move its jaw, lips, tongue, lids and brows over its
  animation (`DH_FACEFX_LOG`, `DH_FACEFX_FORCE=NODE`).
- **Movies**: the Bink movies are converted at cook time (ffmpeg's Bink decoder) into MJPEG
  frames and a WAV soundtrack (`cache/movies`, `dhtool cook-movies`). A map arrived at afresh
  (a new game or story, a journey on; not a save's load) plays its opening movie while it loads
  (`[FullScreenMovie]`'s `map=movie` lines, skippable, with their subtitles from
  `Movies/<name>.txt` and `Subtitles.int`): New Game the Empress's letter over the Tower's
  loading, Daud's stories his monologues before each mission (only the first time:
  `+PlayOnce`); the level waits for it. Each map's loading screen loops its
  `m_LoadingMovieName` (`DefaultEngine.ini`) behind the title and hints; the scripts'
  `SeqAct_ControlGameMovie` plays the Tower's title card, the endings' credits and Daud's
  endings (`DLC06_Outro_*`, `DLC07_End_*`: the localized `_LOC` file where the script leaves
  it off), each pack's movies (`DLC/PCConsole/DLCnn/Movies`) cooked with its maps. Before,
  only the Tower's intro played: Daud's monologues, endings and credits never did.
- **Doors** start as the level leaves them (`m_InitialDoorState`: the Prison cell's is open
  for the interrogation) and tell their scripts when they have swung shut or open (the cell
  locks behind Corvo once closed; the key from the food tray opens it, unlocking and swinging
  it at once). A door swings away from whoever opens it across its face (the mesh's thin
  axis), so corridors stay clear on the far side.
- **The Prison plays through**: the walkway key (on whichever guard's spawner carries it,
  `m_pStealablePickup`; markers follow it on his belt, and a task's several targets
  `m_TargetIndex` all show), the Interrogation Room, the explosive, the main gate (its lever's
  matinee carries the gate's crusher, attached by `Base`), the outer door blown open, the
  dive and swim to the sewers and on to `L_PrsnSewer_P`.
- **Touch volumes** fire on Corvo's whole capsule (as UE3's cylinder does), not his middle:
  flat triggers on the floor work.
- **Saves** keep the scripts' cinematic mode and the HUD parts they hid (the Prison's health
  bar after waking), and put matinee movers' colliders back with them (a gate left open stays
  open to walk through). Loading a crouched save restores the stance, eye height and short
  collision capsule, including in low passages.
- **Particles**: mesh emitters' type data comes from the LOD's `TypeDataModule` (with its
  fixed Pitch / Yaw / Roll), and local-space emitters carry their particles when what they
  follow moves or turns; axis-locked sprites (`ParticleModuleOrientationAxisLock`
  EPAL_X..) lie in the plane UE3's `GetAxisLockValues` gives them with size X along its up
  (the near-death glow fills the view instead of a band down its middle).
  The blood splashes' materials (`SubUV_HeightMap_PMAT`, `Blood_PMAT`, the DLC's
  `DLC07_SubUV_Height_PMAT`: 8 of the 576 shader maps a particle draws with) erode their splash by the
  particle's alpha (`height - alpha`, sharpened by `Mask_Multiply`), which their local vertex
  factory's pixel shader folds to 1; they are drawn with their particle vertex factory's pixel
  shader (`FParticleSubUVVertexFactory`), the particle's colour in its `TEXCOORD1`, so a splash
  shows and wears away over its life as its `AlphaOverLife` rises. Before, every one was clipped
  away. `dhtool particlevf` lists such maps.
- **A pickup's meshes are its own**: those of its name about it (within 2 m, else the nearest).
  The sublevels repeat each other's actor names, and a pickup took every mesh of its name: the
  sleep darts on Corvo's bed at the Hound Pits held another 50 m off, their crosshair box spanned
  the pub, they took the focus from everything in his room, and his bed could not be used to
  sleep (the morning after Campbell, so the story stopped there).
- **Pickups**: notes take their text from their tweak's abstract item (the bread note opens in
  the journal); weapons (`DishonoredInventoryPickup`: the Prison's guard sword, pistols,
  grenades, springrazors, the Flooded District's blades) give what they are; the scripts
  listening to everything Corvo uses (`DisSeqEvent_Interact` without an originator) hear what,
  and compare its tweak lineage (`DisSeqCond_CompareTweaks` "Fallback Related": the sword is
  an `InventoryPickupSwordBase`) for "Take a weapon".
- **Prefab scripts**: a prefab placed in a level runs its instance's copy of the prefab's
  sequence (`TheWorld...Prefabs.PrefabSequence*`); the prefab's own sequences that come along
  in the package are templates and are not cooked, and the instance's ops take what they leave
  unset from their archetypes (the event a PA speaker posts, its damage thresholds and types),
  following the chain of the prefab's edited versions.
- **Damage to things** (`SeqEvent_TakeDamage`, UE3's `HandleDamage`): bullets, bolts, the
  blade, blasts, Wind Blast's cone and thrown or fallen props strike what the scripts listen
  to (by the collider struck, else by their bounds), each as its original damage type
  (`DishonoredDamageType_BulletMedium`, `DisDamageType_Arrow`, `..._FastHit`,
  `DisDamageType_WindBlast`, `DisDamageType_Impact`...) checked by class lineage against the
  event's `DamageTypes` / `IgnoreDamageTypes`, summed to its `DamageThreshold` (100) past
  `MinDamageAmount`, Corvo's only where `bPlayerOnly`, and `SeqAct_SetDamageInstigator` makes
  him answerable for what follows (`DH_DAMAGE_LOG`). People's damage events take their blows'
  types the same way. The scripts' own damage (`SeqAct_ModifyHealth` on a character) is told to
  its damage events as it is dealt, by its `DamageType` and as Corvo's only when the op's
  Instigator is the player, as UE3's `TakeDamage` does: an event the scripts attach just after
  the blow (`SeqAct_AttachToEvent`) doesn't hear it. Before, it was told a frame later, as
  Corvo's: at the end of the House of Pleasure the scripts nick Samuel for a point, then attach
  the event that poisons him should Corvo hurt him; he heard the nick, died at the dock, and the
  mission could not end. It now ends at the boat with its statistics. The tests' `notarget`
  keeps the watch towers off Corvo too.
- **PA speakers**: their prefab hums (`ActorFactoryAkAmbientSound`'s `Amb_Speaker_Noise`,
  started and stopped by `SeqAct_AkStartAmbientSound`); shot or struck, the script destroys the
  joint they hang by (`RB_BSJointActor`: props held by joints fall once their joints are gone),
  the feedback screeches, the speaker drops, its impact wears it down (`SeqAct_ModifyHealth` on
  a prop) and it breaks with its tweak's blast (`PASpeaker_01_twk`).
- **Fires and emitters**: the scripts switch placed emitters on and off (`SeqAct_Toggle` on an
  `Emitter`: fireworks, a puff of smoke) and destroying one puts it out - Wind Blast blows out
  a fireplace (its light off, the flames gone, the smoke rising).
- **Sound through rooms**: the levels' audio volumes (`DishonoredAudioVolume`) and doorways
  (`DishonoredAudioPortal`) are cooked; the room Corvo is in sets the ambience
  (`m_pSoundEvent`: the drone of the street, of the interior); a sound in another room comes
  through the doorways between, from the first of them, muffled by each - its own occlusion, a
  shut door in it (`m_fPlayerSoundOcclusion` / `m_fAISoundOcclusion` of the door's tweak),
  what the scripts set (`DisSeqAct_SetAudioOcclusion`) - and the AI hears through them the same
  way (`DH_AUDIO_LOG`, `DH_NO_ROOMS`).
- **Stopping sounds**: an event's stop, pause and resume actions are cooked (the banks' action
  types 0x01xx, 0x02xx, 0x03xx: 924 in 531 events) and act on what is playing: of the object
  they name and everything it plays under it (`Stop_E`), only what sounds from the same game
  object (`Stop_E_O`: its entity, else within a metre of where it was posted), or everything
  (`Stop_ALL`); a stop fades over its `TransitionTime` after its `DelayTime` (props 0x0e, 0x0d),
  and a delayed one acts on what its own event just started (a guard's
  `Snd_AI_Guard_Head_Scratch_Short` plays its scratch and cuts it off 0.25 s in). Before, these
  were not modelled and did nothing: the scripts' and scenes' loops never ended (the boatman's
  motor, `Snd_Motorboat_Boatman_Stop`, ran on after the ride; the Tower's chain lift,
  `Chain_Lift_Stop`; the executioner's hot poker; the levels' music, `LVL_Boatman_Music_Stop`,
  until other music replaced it).
  The mixing actions are kept too (types 0x06xx-0x0bxx: `Mute` / `Unmute`, `SetPitch` /
  `ResetPitch`, `SetVolume` / `ResetVolume`, 347 more): held on the object they name (and the
  game object, for an `_O` one), easing over their transition, for what plays under it now and
  after. A stinger ducks the level's music: `Music_Stinger_Drama_2` mutes the music's
  actor-mixer over 2.5 s and brings it back 12 s on over 4 s; the animations' sound variants set
  their sounds' level and pitch before playing them (`Not_P_Clothes_Grab_V030`, -12 dB;
  `Not_Door_Snk_Wood_Med_Squeak_cue_P200`, an octave up); the cable cars' and the bridge wheel's
  motors pitch up as they start (`CableCar_Start`, +200 cents over 5 s); and the events that set a
  game parameter (0x13xx, 0x14xx) set it, easing over their transition (the Lighthouse's
  ambience, `Set_State_Amb_LVL_Lighthouse_Ext`, its mix's parameter to 10). Before, the stingers
  played over the music at full, and those variants all sounded alike.
- **Interactive music** (`music.rs`): the map's `DisTweaks_MusicEvents` states for exploring,
  suspense, the fight by its intensity and the chase. A fight's intensity is what each enemy at
  Corvo adds, its pawn's `m_CombatIntensityType` (`EDisCombatMusicIntensityObjectType`) into the
  tweak's `m_fCombatIntensityContribution`: a tallboy 100, at once the fiercest fight music
  (`Music_State_Boyle_Fight_4`), an elite guard or an overseer 2, a guard or a thug 1, a
  wolfhound 0.5. Before, an elite guard's 2 for any whose name sounded strong, tallboys
  included, else a thug's 1. `dhtool patch-music DIR` brings cooked maps' characters up to this.
  A wild swarm at Corvo with no one else fighting him brings the tweak's rat fight
  (`m_pStartRatAttack`: `Music_State_Streets_Fight_Rat`), which was cooked but never played
  (the swarm now marks Corvo as what it is after; it marked itself, and the music never heard
  it: the Prison sewer's swarm of 40 brings `Music_State_Prison_Fight_Rat`).
- **Whale oil tanks** hold their charge (`DisTweaks_WhaleOilBattery`: 50 full); walls of light,
  arc pylons and watchtowers spend it from the tank feeding them (a kill, a shot) and stop when
  it runs dry; the scripts refill them (`DisSeqAct_RefillWhaleOilBattery`; the Refinery's start
  empty) (`DH_TANK_LOG`; the test script's `tankcharge N` and `wallnpc`). A watchtower finds
  the tank in its socket once the level's props are there, or spends from the receptacle
  feeding it (the shipped levels' five towers have neither: they run on).
  Saves and kept level states preserve each tank's remaining charge and the devices'
  rewiring and script-controlled power state.
- **Tallboys' steps**: a tallboy's stilt coming down is the contact system's `Footfall_Tallboy`, not a
  guard's footstep: its thump (`FS_TBoy_Base`, `FS_TBoy_Base_Wet` in water) and its dust
  (`Vfx_PhysMat.FootSteps.fsteps_tallboy`).
  - Its stomp shakes the view (`DisNotify_CameraShake` in `Empty_StompAttack`, from its claw:
    up to 5000 uu/s within 30 m), and folding its stilts a little (500 within 15 m). Before,
    these notifies were not read. The jolt falls off with the distance from its claw and is held
    to the scripts' greatest shake (our reading).
- **Characters' steps in time with their feet**: a character's footfalls come twice a loop of the
  walk or run it plays, its stride the clip's root motion (a guard's run 5.4 m a loop, a tallboy's
  walk 4.3 m, its stilt sounds at 0.69 and 1.57 s of 2.03), not a man's stride for every gait.
  With its loops blended, each foot sounds as it comes down on them. That is when the loops' sync
  position enters the foot's on-ground share around its `m_fOnGroundPct` (left 0.44, right 0.94).
  The share is walk 0.4 and run 0.2, weighted by the blend, as the locomotion node's
  `m_bFootOnGround` keeps it (0x009114A0, as roshan's r614/blink research decoded it).
- **Tallboys** carry their tanks and shields on their sockets (`m_pAttachmentsTweaks`): the
  breakable parts wear down, break at once to the blows their tweak names (a bullet or bolt in
  a tank) and shrug off others (Wind Blast); a tank bursts with its blast and kills its tallboy. Their
  arrows fly (`tallboy.rs`, the bow `NPCFireBow_1` as roshan's r614/blink research decoded it): one
  meant to hit is aimed at the ground under Corvo, leading him, on the arc that brings it down
  there (20 m/s, half gravity), one meant to miss turns aside up to 30 degrees; it bursts where
  it first strikes (`TallboyArrowExplosion_Twk`: 40 within 1 m, nothing at 5 m), and a tallboy
  holds its arrow while one of its own stands within 7.5 m of Corvo. It draws its bow first,
  standing for it: `Empty_Bow_Charged_In`, with its telegraph cue (`Snd_AI_Tboy_Telegraph`, a
  warning), held a breath (`_Charged`; 1.5 s in all, our reading). Then it looses
  (`Empty_Bow_Fire`), or, Corvo lost a moment or the tallboy struck, lets it down
  (`_Charged_Out`).
- **Room reverb**: each room's environment (`m_Environment`: `Room_Medium_Wood`,
  `PC_streets_01`, `sewer`...) is the bank's reverb effect of that name (`Init.bnk`'s RoomVerb
  and Matrix Reverb share sets: decay, high damping, tail level), cooked into the audio index;
  the world's sounds ring in the room Corvo hears from (a small reverb on each, its tail
  outliving the sound).
- **Achievements** (`Twk_PlayerStats`): the 81 achievements' conditions over the 43 statistics
  (kills by weapon through the blows' damage types, NPCs alerted this mission, money stolen,
  bone charms...), judged as the statistics change or when the scripts say
  (`DisSeqAct_EvalAchievement`: the story's). The game-wide statistics ("Kills", "Amount of
  money stolen") are the profile's running totals, as Steam keeps them; those of "this mission"
  the mission's; streaks are so much gained within so long (`m_fStreakValue` /
  `m_fStreakTime`: six kills in a second, a long fall); the distance travelled and the time in a
  host are measured as Corvo goes. Four the original judges itself, though flagged as the
  scripts' (none names them): Shadow as any mission's statistics come up past the prologue
  (`Twk_M0_Prison`), Ghost, Clean Hands and Flesh and Steel as the last one's do
  (`Twk_M8_Lighthouse`), over the whole campaign (earlier missions' kills and detections
  carried; powers acquired = levels owned, Blink the first). Unlocks and totals are kept in `achievements.json` beside the
  options, and each is announced as Steam's overlay announces the original's: a card in the
  lower right ("Achievement unlocked", its name), over everything, the HUD shown or not.
- **Joints**: `DisSeqAct_RBConstraint` given nothing to bind lets its joint go.
- **Moving navigation** (`ArkDynamicPylon`): the navigation mesh riding a mover (the bridge's
  platforms) parts from the rest as its matinee sets off and joins it again once back
  (`ArkSeqAct_ChangePylonConnection`); parted, the characters' paths don't cross onto it
  (`DH_NAV_LOG`).
- **Lens flares** (`LensFlareSource`: the candles' glow, a sewer lamp's): the flare's source
  element faces the view at the source over the scene (`SDPG_Foreground`), sized and faded for
  the view's distance (`DistMap_Scale`, `DistMap_Alpha`), shaded as `LensFlare_PMAT`'s compiled
  pixel shader does (`flare.wgsl`: a round glow to the material's power, dimmer away from the
  screen's middle, the element's colour times the material's, pulsing in its glowing
  permutation, clamped and added); behind a wall it fades (`DH_FLARE_LOG`, `DH_FLARE_NOOCC`).
- **Planar reflections** (`SceneCaptureReflectActor`): the water's materials sample their
  capture's render target (`TextureRenderTarget2D`, half the screen) at the screen's place; a
  camera mirrored in the capture's plane draws the meshes in its channels
  (`ReflectionChannels`: the `Group_1` meshes the levels put there) with an oblique near clip
  along the water (nothing below it), and a flat pass turns its image over into the target, as
  UE3's mirrored view draws it (`DH_NO_REFLECT`, `DH_SHOW_REFLECT` shows the target).
  Screen-relative targets follow the physical viewport on resolution changes; the oblique
  clip preserves the far corner across FOVs, aspect ratios and camera subviews. Each capture is
  its own camera, its own plane and channels, drawing while its `SceneCapture.bEnabled` is set: the
  scripts switch them with `SeqAct_Toggle` on their actors (`SceneCaptureActor.OnToggle`, as roshan's
  r614/blink research found: the Prison sewers' four planes, the street sewers' and the flooded
  streets' one at a time as Corvo goes), saved with the game. Of several drawing into one target,
  the nearest draws (each would draw over the others whole). Before, the captures into one target
  were one camera on the first one's plane with all their channels, always on, so the sewers'
  water mirrored from the wrong height. `DH_REFLECT_LOG`. The materials take a target again when
  it is made anew for the window's size; for a time they kept the first, and in any window but one of
  1920x1080 the water mirrored nothing.
- **Physics bursts** (`RB_RadialImpulseActor`, set off by the scripts' `SeqAct_Toggle`) throw
  the loose props in reach outward (`ImpulseRadius`, `ImpulseStrength`, falloff); thrown props
  hurt whom they strike (their tweak's `m_Damage`, `DisDamageType_Impact`), going faster than
  their tweak has them hurt (`m_fMinSpeedToCauseDamage`: 2.5 m/s by the class, 50 for 38 that never
  do), unless the scripts spare them (`DisSeqAct_NPCIgnoreRBDamages`); spring razors' shrapnel counts as their own
  damage type. Pushes along a line (`RB_LineImpulseActor`, now cooked: `ImpulseStrength`,
  `ImpulseRange`, `bStopAtFirstHit`, along the actor's facing) throw what lies on it within its
  reach, the nearest alone where it stops at the first. The Oil Drop trial's 34 of them throw
  its tanks out of the train's wagons, two to each door, the scripts picking one at random as
  a tank is made there: each tank now flies the way its door's push points (a tank's mass for
  it our reading, 5, so the throws carry the 23 m out and 18 m down to the platform Corvo starts
  on). Before, they weren't cooked, and each tank was thrown at wherever Corvo stood.
- **Dynamic light passes** draw after everything opaque and before the fog and the translucent
  (as UE3 adds its lights), grouped by material and light (`Ue3Material::depth_bias`: their
  order among themselves doesn't matter, adding), sharing one material per surface material and
  light.
- **Dunwall City Trials (DLC05)**, cooked from the install's `DLC\PCConsole\DLC05` (the cook
  indexes the DLC's packages after the game's, reads their texture caches, and its banks join
  the audio cook).
  - *Menus*: the main menu's DOWNLOADABLE CONTENT opens the trials' own movie
    (`UI_ChallengesMenu_DLC05`): the home page, the normal and expert lists (tabs, the grid of
    challenge pictures, their details and medals; expert unlocked at two stars), the briefing
    (`UI_Brief_DLC05`: objectives, scoring, specials with their pictures), the pause menu's
    retry / end with confirmations, and the results (`UI_Results_DLC05`: what the run unlocked
    first - an artwork, a challenge's expert mode - then the score counted up against the
    medals, the rule set's statistics, a new record, then retry / next / exit). Its sounds are
    its sound theme's (`Twk_DisDLC05MoviePlayerResultsMenu`'s `DisUISoundTheme`, over
    `UISoundTheme_Common`): its unlocks open with `UI_OpenScreen`, each line counted and
    confirmed with `UI_Validation`, and it closes with `R_DLC05_ResultsClose`; before, the
    results posted names no bank holds (`UI_R_OpenScreen`, `UI_R_validation`,
    `UI_R_DLC05_ResultsClose`) and those three were silent. The gallery
    (`CM_Gallery_Screen`, `DisDLC05GameInfo.m_Gallery`): 44 pieces of artwork, each opened by
    stars won in a challenge's normal or expert mode (or all of a mode's), in a grid of their
    pictures (the new marked, the locked padlocked with the way to them), and seen large
    (`UI_G<mode>_<name>_L`, the arrows stepping through the unlocked); seen ones kept in
    `dlc05.json`. The home page has the original's five entries (challenges, leaderboards,
    gallery, credits, back). The first visit opens the welcome (`CM_WelcomeDisclaimer_Screen`:
    the challenge kinds, a medal, the stars and the gallery, scrolled within its mask by the
    wheel or arrows; shown once). The credits play the trials' own movie (`CreditsDLC05`, the
    music hushed under its soundtrack). Each challenge loads behind its own loading movie
    (`LoadingDLC05<name>`).
  - *Leaderboards*: the original's were online (Steam). These are local: the leaderboard
    screen (`UI_Leaderboards_DLC05`: the challenge's picture and kind, the arrows to the others,
    the normal and expert tabs, a page of nine rows) shows the profile's own best nine runs of
    each challenge and mode (score, when), marking the last run. Runs that scored are kept in
    `dlc05.json`. It opens from the home page, and from a run's results like the original
    (`OnLeaderboardsClicked`): over the results, back to their menu.
  - *A run* (`challenge.rs`): the briefing, then the game plays the opening (the matinee nothing
    in the scripts starts) and raises `DisSeqEvent_DLC05_Challenge` "Started" when the scripts
    first set the scoring (`DisSeqAct_DLC05_SetScoringRules`: Drop Attack's timer and Corvo's
    release wait for its fly-through and countdown). The scripts' DLC05 actions run it:
    challenge events (`ECE_Challenge_End` / `_Failed` / `_Backup` / `_Restore` / `_Pause` /
    `_Resume` / `_BeginRound` / `_TimeMarker`), timers that write their time (the kill chain's
    starting over at each kill), the HUD's counters, round titles, countdowns, round results that
    hold the game until a way on is chosen, expert mode (its sublevels streamed from the first
    frame), resurrection, healing, infinite ammo, Dark Vision, the clockwork dolls, the DLC's
    achievements, the mystery man's target and clues, equipment unlocks, waves' slowed entrances.
    A death goes to the scripts (`DisSeqEvent_DLC05_PlayerDeath`) rather than the game over menu.
    The scripts' score variable (`DisSeqVar_DLC05_Score`) reads the run's score: Assassin's Run,
    Oil Rain and Race write it into their end's "Final Score: N". Before, it read nothing and
    their final line ended at the colon.
  - *HUD* (`dlc05hud.rs`): the elements of `UI_HUD_DLC05.HUD` as their classes run them (tweens,
    delays, sounds of the HUD's theme, the movie's real time): score and multiplier, timer, kill /
    tank / coin / egg / chance / gate counters, enemies left as skulls, round titles, the count to
    a start, a countdown's hourglass, flair names, round results, a drop's height as Corvo
    falls, a clockwork egg found, the kill chain's gauge and "Chain broken", the mystery man's
    clues then his portrait, and what was unlocked (powers with their levels, upgrades, their
    pictures). Each round's tools are on the number keys and the D-pad as the scripts put them
    (`DisSeqAct_DLC05_SetPowerWheelShortcuts`: the keyboard's ten slots and the pad's four, by
    their `EDisPowerWheelItem`, kept as if Corvo had set them); before, the trials' shortcuts were
    left to the campaign's own filling, so Thief's Dark Vision, Blink and Bend Time round put
    the crossbow on 1 instead of Dark Vision.
  - *Drop Attack's fall* (`DisSeqAct_DLC05_FallSpeedFX`, now cooked and run): its streaks
    (`DropAttack_FX.Effects.CameraSpeed_01`) are held about Corvo's eye, turned by the op's
    `m_CameraFXOrientation` (a quarter turn up: they rise past him as he falls), and its
    `m_CameraFXParameter`, `CameraSpeed_Rate`, goes from none at `m_fMinSpeed` (1300 uu/s) to
    `m_fMaxParameter` (3) at `m_fMaxSpeed` (1400) of his fall (our reading: his downward speed);
    the streaks' spawn rates read it (`DistributionFloatParticleParameter`, now cooked: the
    parameter set, else its `Constant`, mapped from `MinInput`..`MaxInput` onto
    `MinOutput`..`MaxOutput` as `ParamMode` says), so they come as he falls fast and not before;
    its wind plays as it starts and stops (`m_pStartSoundEvent`, `m_pStopSoundEvent`). Before,
    the op only passed its signal on: no streaks, no wind.
  - *Between rounds* the bolts left stuck about are cleared (`DisSeqAct_DLC05_RemoveArrows`,
    `m_bDestroyArrows`: the arena's and Bend Time Massacre's), and the Oil Rain trial lessens Bend
    Time's grey (`DisSeqAct_DLC05_SetBendTimeDesaturation`: its pre- and post-desaturation 0.2
    in place of the node's 0.95); before, both ops only passed their signal on.
  - *The Mystery Man's clues*: a factory makes as many as its `SpawnCount` (the Ex's), each at
    the next of its spawn points (its "Spawn Point" list, the four `OL_ClueChosenHolders`, else
    its `SpawnPoints`), each point standing for its pickup ("Spawned 1" to "4" written and fired,
    the events the scripts hang on it, `DisSeqEvent_PickupPickedUp`, raised as it's taken: "Clue
    found (3 remaining)"); Bend Time Massacre's bonus tanks likewise (three at `TargetPoint_73`
    to `_75`, given only by `SpawnPoints`). Before, a factory made one, at the first point it was
    given (and a tank factory with none, nothing): one clue of the four turned up, so the trial
    couldn't be finished. Saves keep each made pickup's point.
  - *Scoring* (`dlc05score.rs`, the rule sets cooked per map): kills by the victim's story
    group with the modifiers' flair (assassination, drop kill, adrenaline, headshot, in flames,
    dark kill, get back, severed limb, payback, perfect block, low blow, faction combo, power
    combo, their first-use novelty), combo multipliers, round bonuses (expeditious, fencer,
    ghost, invincible, sharpshooter, skinflint), bent-time massacres, chain kills, drops by
    height, chrono and time bonuses, health and mana left, the thief's coins, eggs and stealth,
    the mystery man's clues and target, accuracy, custom rules; vanishing once spotted
    (`ScoringRule_Vanish`, from its settings: out of every enemy's sight for its 2 s with no
    kill in the 2 s before, once a spotting, the first with its novelty); the best kept in
    `dlc05.json`. The rules and modifiers are cooked with their classes' defaults where the
    rule set leaves them unset (Power Combo's +200 within 3 s, Payback's second). Payback
    counts a kill within its window of that enemy hurting Corvo. Power Combo, whose meaning
    the data doesn't give, counts two different powers used within its window before the
    kill. The combos follow their settings: Death Streak's gap between kills, Brutal Streak's
    five by the blade, Multiple Shots' and Blast's windows for shot and blast kills, each
    combo's multiplier gain.
  - *How each died* (`DisSeqAct_DLC05_GetDeathInfo`): the dead one's last blow, its damage type,
    whether Corvo dealt it (`Instigator`) and whether by his own hand (`Damage Causing Actor` his
    pawn: his blade, a choke, an assassination). The trials' scripts sort deaths by it (Chain Kill's
    explosion / electricity / whiskey fire / wall of light / water / impact counts, Bend Time
    Massacre's sword kills), through `SeqCond_SwitchClass`, which now takes the first output the
    class *is* (`IsA`: a grenade's damage is an explosion's), as UE3's does; Corvo is his pawn's
    class, an actor its own. Before, the death was never known (Error every time) and the class
    had to match exactly, so those counts never ran. Script `explode D DMG` sets off a lethal blast.
  - *Out of bent time*: characters whose pawn tweak sets `m_bAlwaysOutOfBendTime` go on
    through bent or stopped time on Corvo's own clock. Back Alley Brawl's Daud fights through
    the world stop his entrance sets off; the same goes for the campaign's Daud, the Outsider
    and Tower Return's executioner. Characters frozen in a stopped world see nothing.
  - *Oil Drop*: the factories' whale oil tanks (cooked as pools of hidden movables per tank
    tweak, coloured by its material overrides) are thrown out of the wagons by the scripts'
    line pushes (`RB_LineImpulseActor`, above) and burst when shot. A shot reaches the damage events the scripts bind to each tank, so their
    gifts are the scripts' own (`<kind>WoTShot`): gold bends time (the world at 0.3) for 2 s,
    pink heals half of Corvo's health, green gives Dark Vision for 10 s, and purple's blast is
    smoke. The scripts also play the combo and boiling-oil cues. Each tank scores, with combos
    within a second, every twentieth, perfect waves and accuracy.
  Remote events pass their instigator on, spawners spawn what the scripts set on them
  (`m_pPawnTweaks`) and spawn again once their last is down - how the arena's waves come
  (`DH_CHALLENGE_LOG`; test commands `killnpc`, `kop`, `aimtank`; `DH_PROP_LOG` for the tanks,
  `DH_TEST_UNLOCK` for the results' unlocks).
- **The Knife of Dunwall (DLC06): Daud.** On the DLC's maps the player is Daud
  (`DisDLC06GameInfo.m_CampaignPawnTweak`: `DLC06_Twk_Player_Daud_Release`), a profile
  `cook-gamedata` makes from the DLC's packages and the game swaps in by the map's name:
  - *Powers*: his tweaks over Corvo's, under the names they play as. Transversal is Blink: his
    reach (11 m, then 16 m), and time stops for the world and for him while he aims standing
    still, even mid-jump (`m_fBendTimeDownTime` at once, back over `m_fBendTimeUpTime`).
    Its look is his effects tweak's (`m_pEffectsTweaks`, `DLC06_Twk_Effects`): its warp warms
    up in 0.45 s and wobbles harder (0.8), the move blurs less (1.2) and distorts less (1.0), and
    the arrival's wobble settles in 0.7 s. Before, his Transversal looked like Corvo's Blink
    (`Twk_Blink`: 1 s warm-up, 0.2 wobble, 2.5 blur).
    Void Gaze is Dark Vision: level 1 shows only the runes and bone charms, level 2 the beings
    through walls, their sight, the items, the security and the sounds made. Bend Time is his
    own. Summon Assassin (`DLC06_Pwr_Assassummon`) sends one of his assassins (the level's
    `m_pAssassinTweaks`: novice, then master), cooked as spawners of the DLC's maps. It is held
    to aim and let go to summon, as its component does it (decoded from the executable,
    `UDisDLC06ActivePowerComponent_SummonAssassin`: the spot 0x00CFA380, the markers 0x00CF3FA0
    and 0x00CF4070, the release 0x00CFA1E0). The aim goes 20 m; stopped within 3 m it looks
    again from the eye moved 30 units up, down, left and right for a reach of 6 m. An enemy it
    meets, or one within 10 degrees in sight, is the target: the assassin goes 3.5 m behind it
    by its own facing, to the navmesh there, and goes for it. Otherwise the aim is drawn back
    0.8 m, and he stands on the ground below it if that is navmesh, he fits there, and it is
    not within 2 m of Daud. The markers show it: the enemy's, or the air's at the aim and the
    ground's under it (`m_pTargetingEffect_Air_Template`, `_Ground_`, `_NPC_`), or the refused
    one with "You cannot summon there." held while it stays so. The aim starts with
    `Snd_Pwr_Summon_Start` and the arms' `Powers_Cast_SummonAssassin_In` / `_Loop`; let go on a
    spot, `_Out` and `Snd_Pwr_Summon_Out`; let go nowhere, put away, or given up with Use
    (`[F] Cancel Summon`), `_Cancel` and `Snd_Pwr_Summon_Fail`. The first assassin about starts
    `Snd_Pwr_Summon_Active`, the last gone stops it. The sounds are the DLC's own banks for
    Daud's kit (his powers, gadgets, wristbow and hand, his assassins' blades, its interface).
    He makes a threatening noise and goes after 5 s out
    of a fight; one at a time; with Arcane Bond II he moves through bent time. As he goes he
    turns to Daud and salutes (`DLC06_TweaksBehavior_AssnSalute`): having fought and within
    `m_fWinAnimMaxRange` (20 m), the winner's `Sword_DepartureSalute` (`m_WinAnim`), else
    `Sword_DepartureSalute_NoFight` (`m_LoseAnim`), with the word for it
    (`DDH_SUMMONEDASSASSIN_LEAVE_WIN`, "It is done.", "Master Daud.", else `_LEAVE_LOSE`,
    "Another time...", 18 voices; none said before), and vanishes once it is done. Before, he
    vanished where he stood. The summoned are named "Assassin", not "Citizen". The Brigmore
    witches calling up a tentacle say so too (`DDH_SUMMON_TENTACLE`: "I call you from the
    Void!").
    - In The Brigmore Witches he summons that pack's own assassins (his pawn's
      `m_pSummonAssassinPowerTweaks`: `DLC07_Pwr_Assassummon`, `DLC07_Pwn_SummonedAssn`, of his
      own faction, `DLC07_Fctn_Daud`, with their own blades and hand). Before, The Knife of
      Dunwall's were summoned in both.
    - With Arcane Bond and Pull both at their second level (`m_RequiredArcaneBondLevel`,
      `m_RequiredLeaderPullPowerLevel`), they pull too (`DisDLC07Tweaks_NPCPullSpell`). A foe
      3.5-25 m off, within 50 degrees and in sight, is torn off its feet and drawn at 5 m/s to
      2.5 m before the assassin, held up 0.4-0.65 m once within 4 m, the assassin casting. Held
      `m_fLiftTimeBeforeCoupDeGrace` (7 s), it is struck down
      (`DisDLC07Tweaks_NPCPullSpellCoupDeGrace`: `Sword_Power_Attract_Attack`, a killing blow);
      a witch blinks out of it after `m_TeleportDelay` (2-10 s). Our reading: 3-6 s between
      pulls (`m_ContextCooldownWhenUnreachable`).
    - With no foe, they tear river krusts off their walls the same way, as their behaviour
      against krusts has them (`DLC07_Bhvr_Assassin_RiverKrustCombat_Default`: within its
      `m_CombatRange`, 6.5-17.5 m, in sight, its `DoPullSpell`). The krust is torn at for its
      `m_fPullDuration` and thrown toward the assassin (`m_RiverKrustImpulse`, 7 m/s).
    - The whalers' own powers against Corvo (the Attract and Teleport spells) were also cast by
      Daud's assassins, of the whalers' faction, at Daud. They are now cast by those against him
      only.
    His passives (Shadow Kill, Celerity, Vitality, Blood Thirsty, Arcane Bond), his
    attributes and his pawn's numbers are his own.
  - *Arms*: his own first-person mesh (`DLC06_Skm_Player_Daud`) with his clips over Corvo's
    (summoning, Void Gaze, the wristbow raised and fired), his sword, and the wristbow on his
    forearm (`Wristbow` socket) with its bolts.
  - *Loadouts, factions, texts*: maps started directly begin with the DLC's loadouts
    (the campaign's for the Slaughterhouse, the fuller default after), now with their
    ammunition and elixirs (`m_Ammo`, `m_ElixirCounts`; Corvo's missions too). The Overseers
    and witches whose enemies include Daud's faction are hostile. The HUD's own strings are used
    ("End Void Gaze").
  - *Shaders*: the DLCs' shader caches (`DLC\PCConsole\DLCnn\RefShaderCache-PC-D3D-SM3.upk`)
    join the base game's in the shader library (802 more material shader maps), so the DLCs'
    own materials draw with their original shaders.
  - *Gadgets*: The Knife of Dunwall's four ammunition types follow Corvo's eight
    (`eDisAmmoType`: explosive bolts, arc mines, chokedust, stun mines), carried up to Daud's
    own capacities (`ExplosiveArrowCapacity`, `ArcMineCapacity`, `FlashSmokeCapacity`,
    `ArcMineStunCapacity`). Their numbers come from his package's tweaks.
    - Explosive bolts (`DLC06_Proj_WristBolt_Explosive`) fly at half a bolt's drop and stick.
      After `m_fDetonationTimer` (0.4 s) they go off (`DLC06_DaudArrowExplosion`: 5 m reach,
      full within 2 m, 50 damage, 50 more to the one they are in).
    - Chokedust (`DLC06_Proj_ChokeDust`, from Daud's grenade hand) is thrown and cooked like a
      grenade. It leaves a 3 m cloud for 3 s. Whoever is caught in it chokes for 4 s, unharmed
      (`m_bCannotKillNPC`), then goes looking for whoever threw it. Rats within 2 m die.
      The choking has its clips (`Generic_SmokeBomb_In`, `_Loop`, `_Out`: the DLC's elite
      guards'). Others double over (`Sword_Stun_Loop`) and come up again as it ends
      (`Sword_RecoveryA` / `B`, which start from that pose: our reading of them).
    - Arc mines and stun mines (`DisDLC06Tweaks_ArcMinePlaced`) are placed on any surface and
      arm in 2 s. They strike anyone outside Daud's factions (`m_FriendlyFactions`) who comes
      into their cylinder (5.12 m across, 2.56 m up and down) and in sight: twice, 1 s apart,
      the lightning drawn from the mine to the one struck. An arc mine's dead are ash
      (`m_bAshDeadPawns`); a stun mine's victims fall asleep, limp (`m_bPutToSleep`,
      `m_bInstaRagdoll`). Spent, the mine breaks. While armed and unspent it can be picked
      back up. Its break's sizzle (`m_pDestorySoundStartEvent`, `Snd_ArcMine_Destroy_Start`, a
      loop after its crack) stops as its pieces settle, 2 s on (`m_pDestorySoundStopEvent`;
      when is our reading); before, it sizzled on for good where the mine broke.
    - Keys 1-0 follow `DefaultUI.ini`'s `m_AutoAssign_KeyboardItemOrder`, Daud's items
      included (its arc mine set at `[29]`, so last). The wheel is the DLC's own movie
      (`UI_PowerWheel_DLC06`, `WheelHandler_DLC06`'s orders and illustrations). The icons are
      `UI_EquipmentIcons_DLC06` and `UI_ItemIcons_Small_DLC06`, and the names are his
      ("Transversal", "Void Gaze").
  Its maps and The Brigmore Witches' (`DLC/PCConsole/DLC06`, `DLC07`) cook with `dhtool cook
  <map>` (`cook-all` leaves the DLC out); once cooked, the main menu's Downloadable Content page
  lists each story by its own name (`t_DLC06_Name`, `t_DLC07_Name`) beside Dunwall City Trials,
  and starts it on its first map (`DLC06_Tower_P`, `L_DLC07_BaseIntro_P`) once a difficulty is
  chosen, as New Game does the Tower. The packs' own spawners (`DisDLC06Spawner`,
  `DisDLC07Spawner`) and krusts (`DisDLC07RiverKrust`) cook as the kinds they derive from
  (`DishonoredSpawner`, `DisRiverKrust`; scene version 160): before, Coldridge's 42 spawners,
  Lizzy Stride's among them, made nobody, and Timsh's estate lacked its master.
  The Brigmore Witches' maps play Daud too, by his own tweak
  there (`DLC07_Twk_Player_Daud_Release`: its powers, passives, attributes, faction
  `DLC07_Fctn_Daud`, interface strings; his arms `DLC07_Skm_Player_Daud` with the pack's
  powers and assassination sets): each story its own profile, chosen by the map (two of the
  same name had played the first, The Knife of Dunwall's, on both). A Brigmore mission's map
  started outright begins with its `PerLevel` loadout (`DLC07_Loadout_Coldridge`, `_Draper`,
  `_Brigmore`); the scripts' checks of what he carried over answer by what he has
  (`DisDLC07SeqAct_CheckPlayerUpgrade`, `CheckPlayerInventoryItem`: before, always "Has"),
  `SeqAct_ToggleInput` holds his controls, the packs' vector sums are done
  (`DisDLC06SeqAct_VectorAdd`, `Subtract`, `Normalize`), and a story's end
  (`DisDLC06SeqAct_EndDLC06`, `DisDLC07SeqAct_EndDLC07`: its chaos's "Save Finished") returns
  to the main menu once its credits are over (the scripts' `start <pack>GameFull_P`).
  - *Pull* (`DLC07_Twk_Pwr_Pull`, `DisDLC07Tweaks_Pull`): held, Daud reaches for what he looks
    at within `m_fMaxDistance` (20 m) and `m_fCheckExtent` (1 m) of the look, in sight, its rim
    showing; let go, it comes. A pickup flies to his hand at `m_fPickupSpeed` (30 m/s) and is
    taken; a loose prop comes into his hands as if grabbed. Each costs as its class does
    (`m_ManaCosts`: a pawn, living or dead, 40; a pickup or a prop 20).
    - From the second level a person is torn off its feet, as the power's description has it
      ("lifted helplessly and can be executed or choked out"). Before, it was flung at him like
      Wind Blast in reverse, landed reeling and fought on. Now (`DisDLC07StateNPCMasterPulled`)
      it plays its pawn's own clips (`DisDLC07NPCAnim_Pulled`: `Generic_Pulled_Front`, `_Left`,
      `_Right` or `_Back` by the side it was taken from, then `_Loop`) and is drawn to him at
      `m_Level2Params.m_fSpeed` (5 m/s), to `m_fMinDistance` (2 m) before him. Within
      `m_fLiftAnimDistance` (3 m) it is held up (`m_bLifted`, `Generic_Pulled_Lift_Loop`),
      its feet `m_fLiftMinHeight`..`m_fLiftMaxHeight` (0.5-1.5 m) off his floor, keeping before
      him as he moves; his arm holds it up (`Powers_Cast_Pull_Lift_In`, `_Lift_Loop`).
    - Held, it can be assassinated or choked out from any side, whatever it knows. It is his
      shield: the blows, shots and spells from its side strike it instead
      (`ePlayerStat_DamageTakenByPullLiftShield`, the "Wall of Flesh" achievement's statistic).
    - He lets it drop with the power again (`_Lift_Out`), or gives it up with Use, by putting the
      power away or being knocked out of it (`_Lift_Abort`). It falls limp with the hold's little
      push (`m_fCancelImpulse`, `m_fCancelHeightImpulse`). A witch blinks out of it after
      `m_TeleportDelay` (2-12 s), as the bone charm's text says.
    - The dead and the unconscious are drawn in too (`DisDLC07StateNPCMasterDead_Pulled`):
      their bodies pulled by the bone their pawn names (`m_PullBoneName`: a Dead Eel's spine, an
      assassin's neck) at its `m_fPullForce` (20 m/s²), held up by `m_PullUpForce` by how far
      below or above him they lie (`DeadPullUpForceSettings`: 15 m/s² from 10 m below, 10 level
      with him, none from 10 m above). Reaching him, a body goes onto his shoulder ("Corpses
      and unconscious bodies are automatically carried").
    - River krusts are Pull's too (its `m_ManaCosts` name them, 40). Before, they could not be
      taken. Now a krust is torn at (`RiverKrustState_BeingPulled`: shut in its shell, shaking)
      for its `m_fPullDuration` (1.3 s), then comes off its wall dead and is thrown at him
      (`m_RiverKrustImpulse`: 7.5 m/s toward him, 5 up, our reading of its frame), falling where
      it lands with its pearl to take.
    - Our reading where the tweaks are silent: the held one goes straight to him (it was in his
      sight); the hold lasts until he lets go; a body's pull is capped at a person's speed and
      spread over its whole ragdoll; the shield covers 0.6 m either side of the line to him.
    - His arms reach (`Powers_Cast_Pull_In`, `_Loop`), cast
    (`_Out`) or give up (`_Abort`: Use, the power put away, nothing there). The scripts bar
    people from it (`DisDLC07SeqAct_SetPullOverride`: Lizzy Stride) and hear of one taken
    (`DisDLC07SeqEvent_NPCPulled`: Started, Finished). The quick-access wheel is the pack's
    own (`UI_PowerWheel_DLC07`: `WheelHandler_DLC07`'s orders, Pull last, its own
    illustration); its icon (`ic_pow_DLC07_pull`), the pack's equipment and item icons, the
    powers' journal art, its tutorial pictures (`UI_Tuto_*_DLC07_SF`) and the mission
    statistics' backgrounds (`UI_MSBg_*_DLC07_SF`) cook with `cook-ui`. Our reading: the
    person's flight (toward him at up to 14 m/s, up at 3, as Wind Blast's push reversed); the
    rats, fish and river krusts its list also names are not taken.
  - *The packs' script hooks*: the scripts let Daud plant something on a character
    (`DisDLC06SeqAct_NPCAddPutPocketInteraction`: the forged document for Timsh, its words the
    thing's own, "Plant Document", reached as a pocket is, from behind and unseen) and hear it
    done (`DisDLC06SeqEvent_NPCPutPocketed`); a river krust's pearl taken raises
    `DisSeqEvent_RiverKrustLooted` (Brigmore's pearls), a character turning on Daud
    `DisDLC07SeqEvent_HostileToPlayer` (the Undine's crew), a body come upon
    `DisSeqEvent_CorpseDetected`, a gun or bow fired `DisDLC07SeqEvent_PlayerFiredWeapon`
    (Corvo shot at in Daud's dream), and the packs' attention events their output for each
    level (`DisDLC06SeqEvent_AttentionIncreasedTo` / `DecreasedTo`: Unaware to Busted). Granny
    Rags' wedding (`DisDLC07TriggerGrannyRecipe`: its cylinder and `m_pAllowedGroomTweaks` /
    `m_pAllowedBrideTweaks`, cooked onto its actor) watches the bodies laid in her circle and
    tells its event (`DisDLC07SeqEvent_GrannyRecipe`) the groom or bride found, lost or changed,
    both there, one gone: the Drapers Ward's "Recreate Granny's Wedding". The
    scripts' `DisSeqAct_CameraShake` jolts the view as a blow does (`m_fShakeForce`, held to
    1500 uu/s). A pickup named for its item ("`i") takes the item's own name where the game's
    list lacks it (the packs' documents; "disabstractitempickup" before).
  - *One story to the next*: The Knife of Dunwall's end (`DisDLC06SeqAct_EndDLC06`) keeps Daud
    as he is and the chaos it ended in (`saves/dlc06_transition.json`), and The Brigmore
    Witches takes him up (`DisDLC07SeqAct_ImportTransitionPlayerData`: "Low Chaos Imported" /
    "High Chaos Imported" with his powers, upgrades, charms, money and gear, whole and with
    the map's counts afresh; "Nothing Imported", and the pack's `NoTransfer` loadout, without
    one). The scripts change Daud's arms (`DisDLC07SeqAct_SetPlayerArmsMesh`: bloodied in his
    dream, an Overseer's coat at Coldridge; the other meshes cooked on his skeleton,
    `Scene::arm_meshes`) and a character's head for another of its type's
    (`DisDLC06SeqAct_NPCSetHeadMesh`: Billie Lurk unmasked, by `m_HeadMeshIndex`);
    `DisDLC07SeqAct_ToggleSaving` bars saving (the intro's dream),
    `DisDLC07SeqAct_ClearTutorials` puts the tutorial lines away, and
    `DisDLC07SeqAct_ClearPersonalRelationship` returns sides to their factions' standing (the
    Dead Eels with Daud and Edgar Wakefield). `DH_SUMMON_LOG`; `DH_GADGET_LOG` (chokedust clouds and who they catch); `DH_PFX_SLOW=<n>`
  (every effect n times slower, to see the briefest: an arc mine's 0.1 s lightning).

## Rules from roshan's r614/blink research

[r614/blink](https://github.com/r614/blink), by roshan (r614), is another Rust/Bevy port of
Dishonored. It is GPL-3.0, and none of its code is used here. Its research notes, decoded from the
original executable and measured in the running game, pointed at these rules. Each was checked
against the install's own data where it carries them, then implemented independently:

- **Kismet flow.** A Switch or RandomSwitch with `bAutoDisableLinks` turns each output off as it
  fires. A RandomSwitch picks only among the outputs still on, until Reset (or, looping, once all are
  off). Without this, Boyle's mansion could leave two sisters looking guilty.
  - A named variable (`SeqVar_Named`) finds a subsequence's own external link of that name
    (`SeqVar_External` with a `VarName`), standing for what the subsequence's caller links there,
    before any farther afield; such links were left out of the lookup before. The Coldridge cell
    control's 32 cell lockers each compare the dials with their own `Solution01..03` that way,
    so none ever matched and no cell opened. The Brigmore Witches' dream fight's helper
    subsequences (`CopyObjectList`, `CheckAngle`, `GetPlayerHeading`) work the same way: the
    dream Corvo's blink points are copied and searched now, and he blinks in beside Daud. Before,
    the search failed (`TeleportFailed` 171 times in one fight) and he never blinked. 186 named
    variables in Coldridge and 8 in the dream resolve now.
  - Events wait `ReTriggerDelay` before firing again; the cooker now merges the class defaults
    (`SeqEvent_Touch` 0.1 s), as it already did for `MaxTriggerCount`.
  - A Delay that is running ignores a second Start unless `bStartWillRestart`, which defaults to off
    (the class default, read from `Engine.upk`).
- **`DisSeqEvent_Assassinated`.** "Started" fires as the victim goes into its part of an
  assassination, finisher or drop kill, whatever it knew. "Finished" fires as the kill lands. It used
  to fire on any unaware death, so a crossbow kill counted as a drop kill in the Drop Attack trial.
- **Hearing.** How far a noise carries comes from `DefaultAI.ini`'s
  `[DisAINoiseManager] m_LoudnessDistanceArray`, by `EAINoiseLoudness`: whisper 3 m, the numbered
  levels 5, 15, 30 and 60 m. It is cooked into the game data for the scripts' noises and into maps
  for impacts.
- **Jumping and falling.** Corvo falls at twice the world's 1500 uu/s², which is how the original's
  800 uu/s `JumpZ` rises 1.07 m and lands after 0.533 s. A fall hurts from
  `MaxSpeedBeforeFallingDamage` (22.5 m/s) and kills at `MaxSpeedBeforeFallingDeath` (29 m/s), in
  proportion between (Agility raises both). Agility's power jump uses the original numbers unscaled.
  Below the persistent level's `WorldInfo.KillZ` a thing has fallen out of the world; a map that
  leaves it unset (most do) has the class's, -262143 uu, about 2.6 km down. Before, such a map
  took 100 m, and the Flooded District's opening, which puts Corvo 408 m down in the Outsider's
  void to walk to him, sent him straight back to its start, so the mission could not begin.
  (Should he fall through a gap in our collision, he is out of the world 50 m below the level's
  lowest solid surface if that comes first, rather than falling for a minute.)
  Leaving the ground in a jump plays the arms' take-off (`Sword_Ready_JumpIn`), then the leap;
  empty-handed, `Empty_Sneak_Jump` and its landing `Empty_Sneak_JumpLandSmall` (the empty set's
  only jump).
  Touching down after a jump or fall plays the arms' landing (`DisTweaks_PlayerPawn_NavigationActions`):
  `Sword_Ready_JumpLandSmall`, crouched `Sword_Sneak_JumpLandSmall`, and past
  `m_fFall_Stun_Vel` (22 m/s) the hard `Generic_JumpLandBig`. None stops him moving (as roshan's
  r614/blink research found). The hard one is `m_Action_JumpLandBig`, which stops him sneaking
  (`m_bAutomaticallyStopSneaking`: he stands once there's room) and takes his left hand until
  its clip's exit (`m_bActionUsesLeftHand`, 0.935 s): no power, gun or gadget until then.
  Agility plays them half again as fast (`LandAnimRate` +50%). What the guards hear of a
  landing is the original's (as roshan's r614/blink research read its landing): none for a fall
  not from a jump that lasted no more than `m_fAnimateFallTime` (0.25 s: steps down are silent),
  past `m_fFall_Stun_Vel` the stun landing (`JumpLand_Big`, 8 m), else nothing for a fall
  begun sneaking (`JumpLand_Stealth`) and 4 m for any other (`JumpLand`), each an anomaly.
  A mantle plays the arms' climb from `Ply_Player_Mantle_at` (in the full-body picker): low,
  medium or high by the edge's height (to 1.2 m, 1.7 m, `m_LowMantleMaxEdgeHeight` /
  `m_MediumMantleMaxEdgeHeight`), the sneaking ones while sneaking or into a space too low to
  stand (he mantles sneaking too, and stays down; the finder measures from his feet either way), empty-handed
  (`Empty_Mantle*`, `Empty_Sneak_Mantle*`) or sword in hand (`Sword_Ready_Mantle*`,
  `Sword_Sneak_Mantle*`), each as long as its climb and at Acrobat's `MantleAnimRate`; the left
  hand keeps what it holds. Edges to 1.2 m are stepped onto at once (`m_bLowMantleUseStepUp`).
  A mantle gives him back his control where its clip says (`DishonoredNotify_AllowMantleEnd`,
  now cooked: a medium edge's 0.45 s of `Empty_MantleMedium`'s 0.7, a high one's 0.72 of 1.03,
  sneaking 0.35-0.72), the arms' clip playing on as he moves; before, he was held for each
  clip's whole length, a third longer.
- **Conversations.** Random branches pick by their percentage weights and avoid repeating
  their last pick; in-turn branches stay on their last output unless they loop; a shuffled turn
  ends on "Depleted". A conversation breaks off on its speaker's death or change of behaviour,
  running its "Interrupted" way to its first line; one that wants the player near walks its
  "Player Walked Away" way once when they leave. Approach hooks fire as the player comes within
  each of their distances; loiter hooks after a stay of 5-7 s (see Dialogue above).
- **Melee defence.** A blow from behind Corvo's view does half damage
  (`m_fOffscreenMeleeDamageReduction` 0.5, at least 1). A tap parry forces a plain block for 0.3 s,
  with no second parry until it ends.
- **The pistol.**
  - A bullet does the pistol's `RangedDamage` plus its own `m_fDamage` (10 + 20).
  - Its range bands count from where it starts, 1.5 m ahead of the eye.
  - It goes through the first person: the next in line takes `m_fPostPiercingDamageRatio` (half).
- **Bend Time** from its tweak, per level. Level 1 runs 12 s with the world at 0.15 and Corvo at
  0.85; level 2 runs 8 s with the world stopped and Corvo at 0.9. Both come in over
  `m_fTimeDilationWarmupTime` (0.15 s) and go out over `..CooldownTime` (0.25 s). Characters
  out of bent time (Daud's assassins with Arcane Bond II) keep Corvo's pace. While it runs,
  glowing specks drift about his eye: the pawn's `m_pBendTimeCameraEffect`
  (`Screen_Effects.PostProcessParticleSystems.ps_outsider_floatingspecs`), held as the camera's
  lens effects are (our reading of how), running out as it ends. Before, Bend Time had only its
  sounds and its post-process.
- **Wind Blast** reaches its `m_Distance` (30 m) within its 135° cone with the factor
  k = (1 − d/R)² × ((cos − cos½)/(1 − cos½))². Its push is `m_Force` along the aim, its height
  raised to `m_ExtraUpForce` × (1 − d/R), times k; a body flies at half that momentum, at least
  4 m/s across. Its damage is `m_Damage` × k, plus `m_HitWallAdditionalDamage` (100) for one
  slammed into a wall. Doors take the same factor.
  - It starts at the cast clip's `DisNotify_WindBlast`, 0.27 s in (and so do Bend Time, at
    `Powers_Cast_BendTime`'s `DisNotify_BendTime`, 0.14 s, and the Devouring Swarm, at
    `Powers_Cast_Swarm`'s `DisNotify_DevouringSwarm`, 0.165 s; before, those two came as the
    key was pressed). It gathers its targets once, then
    its front (`m_Speed`, 50 m/s) reaches each in turn.
  - A push whose momentum reaches `m_fAnimRagdollThreshold` (1000) throws a living character
    (the pawn's reaction tweak, as roshan's r614/blink research read it; a level 1 blast at 2 m
    gives some 1800). It flies on its push a moment, falling, with its throw's clip by the side
    the push came from (`Generic_WindBlast_Front`, `_Back`, `_Left`, `_Right`, to its
    `DishonoredNotify_Ragdoll`), then goes limp. From `m_fFullRagdollThreshold` (3800) it goes
    limp at once. Thrown, it is out of everyone's way, and can't be choked or possessed while it
    lies there. Once still, it gets up from where it lies: from its back (`Generic_RagdollToBack`)
    or its front (`_ToFront`), by which way its chest faces, turned so the clip's lying body lies
    where its own did. Then it recovers from the stun (`Sword_RecoveryA` / `B`, `Empty_` with its
    hands empty), standing for it all. Pushed less, it reels back
    (`Sword_HitWindblast`). Blown out of the world, it dies.
  - Loose props in the cone are blown about too, the heavy ones less.
- **Possession.** Anyone not choked can be possessed (`Twk_Possessable_BaseNPC.m_AwarenessSettings`),
  combat included. The target is chosen with the angle weighted ten times the distance, plus its
  priority: combatants over civilians over animals. Someone he comes out of is thrown off as he
  does (`Empty_Unpossess_Eject`), then dazed, with its line (`_Dizzy`, 3.5 s), or retching, with
  its sick (`_Puke`, 6.1 s), one or the other (our reading), standing for it all. Walking a
  person up to someone unwary has them ask after the host as it comes within the hook's 2, 5 or
  10 m (`DDH_FRIEND_APPROACHES` for one of its side or allied, else `DDH_NEUTRAL_APPROACHES`: "Hey, you
  don't look so good.", "You alright? Too much whiskey?", 150 voices, whose graphs ask whether the
  one come near is possessed). The host says nothing of its own while he is in it (before, a
  possessed guard coughed and muttered its patrol's chatter as he walked it); thrown off, its
  daze's clip cues its confusion (`DDH_COMBAT_CONFUSION`, `PossessionConfused`: "Where am I?").
  The power is
  aimed while held and cast as it is let go, as its component does it (decoded from the
  executable, `UDishonoredActivePowerComponent_Possess`: the tick 0x00BFD6D0 runs a state, the
  aim being state 1, 0x00BFD300; let go 0x00BF3790; given up 0x00BFB520), so a tap possesses as
  before. Held, the hand comes up (`Powers_Cast_Possession_In`, `_Loop`) and the host the aim
  settles on wears its possessable's highlight (`m_pTargetingHighlightEffect`: a person's
  `PossesTarget_Human_01` at the chest, a rat's `PossesTarget_Rats_01`). Let go on a host he goes
  in (`_OutUU`); on none the aim ends. `[F] Cancel Possess` (`m_InteractionTexts[24]`) gives it
  up with `m_pCancelSoundEvent` and `_Cancel`, and the power waits `m_fCancelCooldown` (1 s).
  Inside someone, Corvo uses what the host's possessable tweak allows
  (`m_bCanUseUsablesWhilePossessed`: a person's `Twk_Possessable_BaseNPC`, no animal's): doors,
  levers, lockers and panels, but for the 98 that say otherwise (`m_bUsableWhilePossessing` off: the
  ways out to other maps, Tower Return's audiograph panel), and he takes what lies about, for Corvo
  (a pickup's user is a possessed pawn's own player, 0x00A2AFE0), but a rune: "(cannot pick up Runes
  during Possession)" (`m_bNotUsableWhilePossessing`, 0x00C27850, both decoded for this rewrite). No
  pocket is picked, nothing planted, no body lifted, and a rat or hound uses nothing at all. Before,
  a possessed person opened doors and could do nothing else.
  The aim settled on someone he may not take (the scripts forbid it: Slackjaw, the bridge's
  guards; or a story character they don't allow), the possessable's
  `m_DisallowPossessionMessage` stays up while the aim does ("This target cannot be possessed right
  now"), only while aiming, as the exe's refusal state holds its tutorial line (0x00BF66A0).
  While aimed, the left hand glows with the power's own effect (`m_pHandCastParticle`,
  `Possession_HandCast_01`, at `m_HandCastParticleAttachSocket`, `LeftHand_PowerCastA`), put out
  as the aim ends, and not shown while he swims or hangs on a chain (the component's tick,
  0x00BF37E0, keeps it on in the aim's state unless the pawn's physics is swimming or ladder).
- **A shot's blast.** Everyone close before Corvo's pistol as it goes off is hurt, not only the one
  his ball strikes (`DishonoredDamageType_BulletBlast`): 15 (`m_fSpreadDamage`) to each within 9 m
  (`m_fCloseRange`) of a point 2 m behind the muzzle (`m_fSpreadDistanceFromBullet`) and 22.5 degrees
  of his aim (`m_fSpreadAngle`), in plain sight, knocked down as by a ball; an explosive bullet's, 5
  within 3 m (found by roshan's r614/blink research, 0x00C36E50, decoded for this rewrite). Before, a
  shot into three guards at arm's length hurt one.
- **Coming down on someone.** Corvo landing on a character without striking staggers it, or knocks
  it down where he falls at 13 m/s or more (`m_fMinCrushKnockdownSpeed`), unharmed, and it turns on
  him (`DisDamageType_CrushPush`, `_CrushKnockdown`, 0x00B57AF0, decoded for this rewrite); he is
  thrown off it, up and aside, as the engine's `JumpOffPawn` has it. Before, he stood on its head and
  it never noticed.
- **Melee timing.** A blow lands where the original's zone handler opens the damage: in the last
  `m_fDamageZoneMaxTime` of its clip's `DishonoredNotify_AttackZone`. That is 0.29 s into Corvo's
  swing (blink measured 0.30–0.35 s).
- **Chained blows.** A swing lasts until its clip may be broken off
  (`DishonoredNotify_AttackInterruptable`: 0.57-0.63 s), and a press while its clip takes the
  next (`DishonoredNotify_ChainInput`, from about 0.27 s to its end) is kept and starts that
  blow at the clip's `DishonoredNotify_ChainExit`, as roshan's r614/blink research decoded the
  swing's `m_ChainInputZone` and `m_bQueuedChain`; a press before the window is not. Before,
  every swing was over at 0.48 s and only a press after that started another, so a press a
  little early was lost and mashing swung faster than the original allows.
- **Swing clips.** Corvo's swings play the `_Small` clips (`Sword_Ready_Attack{Right,Left}_{A,B}_Small`,
  and the sneak's `Sword_Sneak_Attack_Small`), which blink captured the original playing. A swing
  that is stopped short bounces back with the clip for that state (blink decoded the melee
  states `eDisWeaponMeleeState_BigHit` and `HitEnvironment`):
  - a guard's blade parrying it plays its `_Big` clip (the sneak's is `_BigNpc`);
  - a wall within 1.3 m of the eye (our reading of the sweep) plays its `_Big` clip (the sneak's
    is `_BigWall`), with the contact system's sword sparks and sound for the surface (`Sword`).
- **Walls of light.** One shocks Corvo for its `m_Damage` (100) as he touches it, rather than
  killing him outright, so health upgrades can survive it. While Bend Time stops the world it can be
  walked through. Those it kills are electrocuted and vanish, and so is a body that touches it (at
  a kill's cost of its tank), unless Corvo carries it through; a bolt, dart or grenade meeting it
  is destroyed with a shock, bursting and sticking nowhere (the wall's `TakeDamage` from a causer
  that isn't a pawn), as roshan's r614/blink research decoded `DisWallOfLight`.
  - *What is seen of it.* The wall itself is never drawn: its mesh is the editor's
    (`walllight_visible_in_editor`, `HiddenGame`) and the actor hides itself as it is placed. While
    powered, its spark emitters on the pylons (`m_SparkEffects`, placed `Lightnings`) crackle; every
    `m_fMinSparkInterval` to `m_fMaxSparkInterval` (2 to 3.5 s) a spark (`m_CrossSparkEffect`,
    `Lightnings3_random`) leaps from one of them to another for `m_fSparkDuration` (0.17 s). What it
    shocks takes its beams (`m_Beams`, placed `Lightnings2`) from the pylons for its kill effect's
    `m_ActivationTime` (0.1 s): a character's, each from its corner of the wall into the limb its
    death clip names for that corner (`DisNotify_SetLightningTarget`, now cooked: in
    `Generic_Electrified` the top bolts into the hands, the bottom into a foot; before, every
    bolt met at the middle of the body), and a bolt or dart it destroys its own shock particles
    (`ps_shock_electrified`). (The placement 0x00A28D80, tick 0x00A3EEE0 and beams 0x00A30CA0,
    decoded for this rewrite from the user's own Dishonored.exe, as roshan's r614/blink research
    found them too.) The rewrite drew a glowing sheet of its own before.
  - A bolt meets the wall on its way, not only where a frame leaves it: the path it flies in a frame
    counts, so a fast one no longer slips through to whoever stands behind; and the kill cam
    doesn't follow a bolt a running wall will stop.
  - *Electrocuted* (`StateNPCMasterDead_Electrocuted`, with `DisTweaks_NPCPawn`'s settings). One
    struck standing plays its own death (`DisNPCAnim_DeathWallOfLight`: `Generic_Electrified`),
    lightning playing on its limbs: `ps_electrified` on the twelve bones of `m_ElectrocutedFXs`, with
    the hands' and feet's own (`_ArmLeft`, `_LegRight`...). It is drawn at once with
    `m_pElectrocutedMaterial` (`Electric_Vanish_inst`: black, its lightning crawling over it); from
    `m_fElectrocutedFadeBegin` (0.5 s) its `O_Opacity` falls from the material's 1 to
    `m_fElectrocutedFadeEnd` (0) over `m_fElectrocutedFadeDuration` (1.5 s), the material's noise
    mask eating the body away, and nothing is left. A body goes the same way, lying as it is. That
    the fade's begin is a time and its end a value is our reading: the mask leaves nothing of the
    body below 0.5, so the fade cannot start there. One struck standing now fades as its death
    clip says (`AnimNotify_PawnMaterialParam`, now cooked with every parameter it sets):
    `O_Opacity` at 0.5 (0.6 a woman's) and its lightning's `LightningBrightness` at 20 as it is
    struck (0.05 s), then `O_Opacity` to 0 over 1.5 s from 0.15 s, gone at 1.65 s; before, it
    stayed whole for half a second and its lightning kept the material's own dimmer glow. A
    body still takes the settings' fade. `DH_WALL_LOG` logs the walls' state and who
    they strike; the test script's `rewire` turns the nearest wall on its owners.
  - *Shadow Kill* (`DisTweaks_NPCPawn`'s settings): its dead burn away. After
    `m_fShadowKillDelay` (0.1 s) the body takes `m_pFieryMaterial` (`Shadow_kill_inst`, black) and
    its limbs, spine and head smoulder (`m_ShadowKillFXs`: `ps_SK_Leg_Arms` on its ten bones,
    following them as it falls); over `m_fShadowKillFieryDuration` (2 s) the material's
    `F_Firy_Amount` goes from 1 to 0.62, below which its mask leaves nothing (our reading of what
    the duration drives), and it is ash. Before, one puff played where it fell and the body was
    simply gone 0.6 s after its death. (What `m_fShadowKillFadeToBlackDuration` fades isn't known:
    the material is black from the start.)
- **Autosaves.**
  - A level script's autosave is denied while Corvo is fighting, unless it is a mission's start or
    `m_bEvenInCombat`.
  - Autosaves take two slots in turn and never overwrite the newer one. A mission's start save
    (`m_bMissionStart`) has its own slot per mission.
  - An autosave waits until saving is allowed, rather than failing.
  - Arriving in a map autosaves, except when loading a save; the trials keep no saves.
- **Physics volumes** (`zones.rs`). A `PhysicsVolume`'s pain (`bPainCausing`: `DamagePerSec` every
  `PainInterval`, and on entry) and push (`ZoneVelocity`: all of it falling, a little walking) now
  apply. These are Boyle's spiked fences, which hurt and shove Corvo off. The volume he is in is the
  highest `Priority` one around his centre.
- **Volumes the scripts switch on and off.** A volume that starts colliding with nothing
  (`bCollideActors` false, cooked as `off`) now does nothing until the scripts give it collision.
  Its pain and push, its touch events and its blocking all wait for that.
  - `SeqAct_ChangeCollision` on a volume sets it by Dishonored's `ECollisionType`. `BlockAll` and
    `BlockMovement` block; the touching kinds only touch; `NoCollision` turns it off; the op's
    unset default (`COLLIDE_CustomDefault`) gives back the actor's own. Before, an unset type was
    read as `BlockAll`.
  - `SeqAct_Toggle` on a volume or a trigger turns its collision on, off or over, as
    `Volume.OnToggle`'s `SetCollision` does. On a forbidden zone (`DisForbiddenZone`) it enables
    or disables the zone, keeping its factions: Boyle's guards turn on Corvo by the balloons once
    they are popped. Before, these toggles went nowhere. Inside, they take him for an enemy as before.
  - `SeqAct_Destroy` on a volume or a trigger leaves it colliding with nothing. Before, the 30
    triggers the stories destroy kept firing.
  - `SeqAct_Toggle` on a usable object (`DishonoredUsableObject.OnToggle`, our reading of its
    native half) turns it off, on or over: one turned off shows no prompt and can't be used till
    turned on, kept in saves. In the Draper's Ward sewers the water control station is turned off
    as the Valve Wrench goes on, and the valve's own off/on carries the task to "Clear whatever is
    blocking the Water Machinery". Before, these toggles went nowhere: the station kept the
    crosshair and every press of it said "USED", so the valve could not be turned.
  - `DynamicBlockingVolume`s are solid now, and switch with the scripts too. These are Boyle's
    other boat made solid, the Tower's way barred while the Empress reads the letter, Streets1's
    safety wall, the bridge's wheel, and the hub's. Before, only static `BlockingVolume`s were.
  - The collision the scripts set is kept in saves and put back on load. So are the triggers
    used with something carried. Before, a reload forgot both.
  - The lighthouse's shaft (`PhysicsVolume_24`, a drowning volume that starts with no collision)
    hurts only once the lift is up. The scripts give it `COLLIDE_TouchAll` then. Before, it
    killed Corvo on the way up. The bridge's nine pain volumes now also wait for the scripts.
- **Chaos** is the original's score (`DisDarknessManager`), replacing a guess from the share of
  people killed.
  - Deeds raise the score. Each of the player tweak's `m_Deeds` counts a statistic: kills of
    victims whose tweak lineage holds its tweak and none of its exclusions, alarms rung, or bodies
    found the first time. At its threshold it adds its points and starts again.
  - Corvo's deeds: each civilian (not the weepers) +6, every fourth guard, thug, overseer, assassin,
    tallboy or weeper +6, every fifth alarm or body found +6. Daud has his own 14 deeds and steps.
  - Only kills credited to the player's side count (the kill report, 0x00B73990, as roshan's
    r614/blink research read it): a watchtower's arrows or a wall of light kill for Corvo only
    once he has rewired them. (The Distillery District's opening, where the tower shoots the
    weepers at the checkpoint, had counted eight kills against him and raised his chaos.)
  - The level is the last of `m_DarknessLevels` the score reaches (0, 12, 48, 72, 96...). A mission
    is high chaos at its `m_MissionChaosThreshold` level, its statistics at the scripts' own (see "What the
    scripts' ops are told"). The scripts' `DisSeqAct_AddDarkness` adds
    points, never below 0. Mission end clears the deed counters and keeps the score.
  - `DisSeqVar_Darkness` reads the score, `DisSeqVar_DarknessLevel` the level.
  - Dialogue's `DisConv_CompareDarknessLevel` now branches (same / lower / higher), inside
    conversations too: the Pub's and the Streets' chaos lines.
- **Noises carry the original's loudness and context.**
  - Running steps carry 6 m, sprinting 12 m, landing 4 m (a big fall 8 m); sneaking and crouched
    landings are silent, and so are running and sprinting with the Silent Movement upgrades.
    Corvo's steps are his arms' locomotion loops' footfalls (`DishonoredNotify_Footfall`: twice
    a loop, every 0.47 s of a run's, 0.27 s of a sprint's, 0.67 s of a walk's or sneak's, at the
    rate the arms play them), as his pawn's footfall (0x00B66ED0) makes them; his body tweak
    doesn't make its own (`m_bGenerateFootfalls`). Before, they were paced by a timer.
  - Blades meeting and blows carry 8 m (a threat); the pistol 60 m and its bullet's impact 30 m
    (danger); a grenade 25 m; a death rattle 3 m. The crossbow makes no noise firing.
  - A guard's attention rises by the context's own amount (anomaly, threat, danger, death rattle,
    help, alarm), then to at least its level, as roshan's r614/blink research found. It reaches
    busted only where the noise's reason may take it there (the attention tweak's
    `m_ReasonSettings`, `m_bCanIncreaseToBusted`): a guard's for a cry for help
    (`DACRT_HeardHelpRequest`, +1.0) does, so a guard hearing one comes running after Corvo,
    fully alerted, to where the cry came from; sounds (`DACRT_Heard`), death rattles and alarm
    bells don't. Before, no noise did.
  - Civilians panic at the noises their brain's panic behaviour lists (`m_HearNoise`'s
    `m_ScaryNoises`, cooked per character: every shipped civilian brain lists alarm bells, cries
    for help and death rattles), and at the rest of `TweaksBehavior_Panic_Civilian`'s triggers as
    roshan's r614/blink research listed them: a body in their sight (a corpse, a death), a guard
    fighting in their sight within the group distance (10 m), another civilian panicking within
    it (seen or not), and being struck. One starting to run cries for help (a 15 m call the
    guards hear). Caught, Corvo within 3.5 m of it (`m_fCowerReactionDistance`, 350 uu), it
    gives up running and kneels to beg facing him (`m_eCaughtReaction`: `EReaction_Beg`;
    `Empty_Beg_Kneeling_In`, the loop, `_Out`; a set without them cowers where it stands,
    `Empty_Idle_Panic_Recover`), pleading every few seconds (`COMBAT_BEGGING`: "Help me!") and
    crying for help again; once he has backed off a moment it gets up and runs on. Run as far as
    its flee points go, it cowers there.
  - Each character's own panic behaviour (`DisTweaks_AIBehavior_Panic`, cooked per character)
    says which of those triggers it heeds: conspirators panic at a death, a fight or another's
    panic but not at a body come upon; a swarm that would attack (Corvo's, or a level's grown to
    its `m_InitialRatCountToBeAggressive`) in sight sets those listing `SeeRatSwarm` running,
    Sokolov's servants and the other unarmed on the guards' side among them.
  - The triggers' own conditions, decoded for this rewrite from the user's own Dishonored.exe
    (the panic process's stimulus handlers, 0x00B695D0):
    - `m_SeeEnemy`: one that takes Corvo for an enemy runs once its attention on him steps up
      to busted, from where it believes he is (0x00B22DA0, 0x00B61680). Servants, and civilians
      who turned on him (carrying a body before them, striking them), now flee and cry for help
      instead of standing about in a fight they can't join.
    - `m_HearNoise`: a cry for help or an alarm bell sets them running whoever raised it. A
      death rattle or any other noise its list names does only if its maker is its enemy: a
      victim's death rattle is its killer's, so a civilian neutral to Corvo no longer runs from
      the rattle of one he killed out of its sight.
    - `m_AttackedMelee` / `m_AttackedRanged`: struck, those with them run from whoever struck
      them, friend or foe. One neutral to Corvo takes him for an enemy once he has done it harm
      (0x00B23780).
    - Which are on is each character's own (every rule is off unless its tweak sets it):
      guards have none but the last survivors. `m_WithinDangerZone` is read by nothing.
    - The statistics count a civilian killed by what it is, not by how it stood to Corvo when
      it fell.
  - Guards: the last survivors. A city or lower guard (`m_LastSurvivor`) counts each of its own
    that falls to Corvo, forgetting falls older than `m_fKillCountResetTimer` (20 s); with two
    counted (`m_iKillCount`), Corvo within `m_fFearDistanceFromKiller` (25 m), it fighting him and
    no more than `m_iSurvivorCount` (two, itself among them) left fighting him, it panics and runs
    from him, at most `m_PanicCountLimit` times (twice). Running heedless a moment
    (`m_fFreeFlightTimer`, 2 s), it turns and fights again once he is on it (within its
    `m_fCowerReactionDistance`, 6 m; `m_eCaughtReaction`: `EReaction_Fight`). (The kill handler,
    0x00B617C0, decoded for this rewrite from the user's own Dishonored.exe.)
- **Corvo's magic seen** (`magic.rs`), as the original's power broadcaster (0x00BF9FB0), the
  brain's witness rule (0x00B23E50) and `DisBehaviorMagicResponse` have it, decoded for this
  rewrite from the user's own Dishonored.exe:
  - What is seen: Blink (Corvo vanishing as it starts, appearing where it ends, if he moved),
    Possession (vanishing into a host, appearing out of one, told for
    `m_fMagicalAppearanceDelay`, 0.8 s), Bend Time stopping the world (vanishing; appearing as it
    ends) or only slowing it (a spell, as it ends), and Wind Blast, the Devouring Swarm and
    Summon Assassin (spells). Dark Vision is never seen. Those who see him take it.
  - Busted on him, a character reacts to a spell or to his appearing. His vanishing gives it 3 s
    in which it reacts if it loses him. Not busted, his appearing catches its eye
    (`m_IncreaseForMagic`: a guard +0.1, to head-tracking) and gives it 3 s in which it reacts
    if it finds him.
  - Its reaction comes 0.2 to 0.3 s later (`m_MagicReactionDelay`): its line
    (`DDH_MAGIC_WITNESSED`, or `DDH_MAGIC_DISAPPEARED` when he vanished), the witnessed hook's way
    by the power seen (`DisConv_Hook_WitnessedMagic.m_MagicTypes`, its component class: Bend Time,
    Blink, the swarm, Possession, Wind Blast, and the packs' Summon Assassin, Transversal Assault
    and Pull, as roshan's r614/blink research found the hook filters them; a power it doesn't list,
    nothing; the guards' ways for the swarm and the wind say something one time in three). Before,
    every power took its first way. When he vanished from it
    and it isn't his ally, it turns to where it saw him and is taken aback
    (`DisNPCAnim_MagicLostTarget`: `Sword_` / `Empty_Magic_OutOfSight`), in a fight too, the
    behaviour's slot standing above it (`EAISlot_Awe`). Before, every unwary guard seeing a Blink
    played the clip, and every power, Dark Vision too, drew the line.
- **Danger zones** (`danger.rs`), as the original's AI danger manager keeps them
  (`DisGlobalAIDangerManager` and the brains' `DisSteeringInfluence_Danger`, decoded for this
  rewrite from the user's own Dishonored.exe):
  - Who lays them, one shape each: a watch tower shooting at what it has in sight (a sphere about
    its middle, `m_fArrowDangerRadius`: 30 m on the city's towers, renewed while it shoots), a
    tallboy fighting (a sphere about where it knows Corvo to be, 20 m), a grenade (about it as
    it leaves the hand and where it strikes, its reach x `m_fAIDangerRatio`: an overseer's three
    times its blast, for the rest of its fuse), an overseer's throw (a capsule to its target,
    `m_fGrenadeDangerZone`, 1 s), a tallboy's arrow in flight (a capsule 20 m across along the
    next 2 s of its path), and a fighter's line of fire. A fighter whose combat behaviour manages
    projectile danger (`m_bManageProjectileDanger`: guards, officers, assassins, the Bottle
    Street thugs; not plain overseers, tallboys or wolfhounds) lays a capsule from its left arm
    (a thug's head: its `m_SecondaryUsageInfo`'s `m_AttackOrigin`) to Corvo while no ally stands
    in it. The capsule is as wide as its ally check (`m_AllyCheckDimensions`: 0.8 m, a thug's
    1 m), starts that far on, and lasts 1.5 s; there is none with him within twice that
    (ManageAttacks' think 0x00B47880). So the others keep out of each other's line.
  - Each pushes a character in it away (`1 - d²/r²`; not the one that laid it); the pushes
    summed, at most 1, eased towards and faded in at its brain's `m_DangerSteeringSettings`
    (2 a second; none for Brisby, Samuel, the weepers, the Outsider, and fading out while it
    escapes a grenade). The push bends its way as it moves (standing, it isn't moved), and a
    fighter facing Corvo steps back from danger ahead of it or aside from one at its side, the
    way it is pushed, as its steps' cooldowns allow (ManageAttacks 0x00B3A300). So guards keep
    out of a tower's fire and give a tallboy's arrows room.
  - A character set on fire (an incendiary bolt's, `StateNPCMasterActionImmolate` with the
    bolt's `m_ImmolationParams`) lays one about it while it burns, `m_fAvoidanceRadius` (2 m),
    renewed each moment (the original's lasts about a frame), and makes its noise every
    `m_fNoisePeriod` (1 s: `EAINoiseContext_Danger` at `EAINoiseLoudness3`, 30 m). Before, it
    made one 14 m noise as it caught, and the others walked through the flames.
- **Keeping out of each other's way** (`avoid.rs`), as the original's avoidance does (Arkane's
  `ArkAvoidable`, decoded for this rewrite from the user's own Dishonored.exe: the manager's tick
  0x00938440, a character's setup 0x00B7CD10, the locomotion's fold 0x0094A630):
  - Each character, and Corvo, has a radius and a force. A character's radius is 10 uu
    (`m_fAvoidanceDefaultRadius`), 20 while it fights or runs (`m_fAvoidanceFightingRadius`,
    `Twk_Pawn_DefaultNPC`'s `m_fAvoidanceRunningRadius`), eased there at 100 uu a second. Its
    force is 1, and 10 while a clip carries it (`m_fAvoidanceRootMotionForceMultiplier`), eased at
    10 a second. Corvo's radius is 60 and his force 2 (`DisTweaks_PlayerPawn`).
  - Each pair less than 3 m apart in height pushes apart along the line between them. The push
    is full within their radii summed, then falls off to nothing at three times that (80 uu at
    least: two walkers within 0.8 m, a walker within 2.1 m of Corvo). Unequal forces share it out:
    each is pushed by twice the other's force over their sum, the one giving way at most in full.
    So a character gives way to Corvo, and hardly moves one a clip carries.
  - Corvo is never pushed. A character's pushes, with the danger zones', bend its way as it
    moves, together at most a full stride (standing, it isn't moved). So a guard walking at Corvo
    slows and steps round him, and passers-by keep apart. Before, characters walked into each
    other and Corvo, and only a random sidestep got them unstuck.
- **Walls and pylons no one trusts** (`distrust.rs`), as the original's AI keeps whale oil
  devices in mind (`AIKnowledgeRecord_WhaleOilDevice`, decoded for this rewrite from the user's
  own Dishonored.exe):
  - A character who sees an ally (by its faction's allies) killed by a wall of light or an arc
    pylon Corvo rewired stops trusting that device for as long as it lives. It must be fighting
    or searching to take it so. It then finds its way again.
  - While anyone distrusts it and it runs, the device lays a zone: its meshes' box grown on every
    side by half its half size's length. The zone pushes only those who distrust it, as a sphere
    about its middle. They don't strike at Corvo in that box or across it.
  - Walls of light bar paths (each wall's path cost is the original's blocked 10,000,000, which
    its search refuses). This holds only for a wall that weighs paths (`m_bWoLAffectPathFinding`,
    off on a few) and is switched on, with a charged tank. By the brain's
    `m_eWallsOfLightConfidence`:
    - civilians, assassins and the like (Fear) never path into one unless they panic;
    - guards, officers and overseers (Confident) path through their own faction's walls (rewired
      or not) until they see one kill. Where the only way runs through a wall, they wait.
  - So the first guard to chase Corvo through his rewired wall dies in it, and those who saw it
    stop at the wall. Pylons weigh no paths (`m_bAffectPathFinding` is off on all 14 placed).
- **Pursuers through the door.** Guards hunting Corvo follow him into the next map, as the
  original's travel manager has them (`UDisNPCTravelManager`, decoded for this rewrite from the
  user's own Dishonored.exe: leaving 0x00AE2300, arriving 0x00AE2C90, the delay 0x00AE3760, going
  home 0x00AE0AE0).
  - Who: as he leaves a map, each enemy fighting him (its attention busted) goes after him, at
    whatever distance, unless it is down, choked, being assassinated or burning
    (`m_DisallowedNPCStates`). One frozen by Bend Time, carrying a key, or held to a tether he is
    outside of stays behind and forgets him.
  - When: each comes through d / (its run speed x `m_fTravelingNPCSpeedModifier`, 1.5) +
    `m_fTravelingNPCDelay` (5 s) after him, d its distance from him as he left.
  - Where: the map's travel spawners (`DisTravelSpawner`, 285 of them in 25 packages) that list his
    destination's tag (`m_PlayerTravelLocationTags`) and make the same kind of character bring
    them in, one each, in turn. Only the nearest `m_MaxTravelingNPCs` (3) come; the rest stay
    home. They come in hunting him, at their own health. A travel spawner makes no one else:
    what a placed one leaves unset its class's default gives (`Default__DisTravelSpawner`:
    `m_bSpawnOnBeginPlay` off, `m_bCanSpawnWhenVisible` and `..WhenPlayerNear` on). (The
    cooker had read only the placed spawners' own values, so every map began with its travel
    spawners' characters too: 54 more in the Distillery District, 36 in the Golden Cat.)
  - After: one that loses him walks back to where it came in and goes home through the door. The
    next time he is in its home map it stands where it was, its memory of him gone. One that
    dies stays where it fell, and one chased back home comes through as itself. The trips are
    kept in saves.
- **The alarm bell.** A guard who has found Corvo, within `m_fNPCGoToAlarmCloseness` of a bell,
  runs to it (the nearest of them; not with Corvo on him) and rings it after `m_fWaitTimeBeforeRing`,
  pulling its lever (`Sword_TriggerAlarm`, standing for it),
  when the sighting finds it alone (none of its own within `m_fCompanionRange`, 20 m:
  `TweaksBehavior_TriggerAlarm_Default`'s `m_fAlarmChanceUponSighting_Alone` 1, in a group 0) or it
  saw one of its own die (`m_fAlarmChanceUponWitnessDeath` 1); a body it comes upon later, or a
  cry for help, doesn't send it.
  - Its noise (60 m, an alarm) goes out after `m_fAlarmRingDelayBeforeAINoise` (2.5 s).
  - It rings while anyone still hunts him, then every bell waits 10 s. It also keeps ringing
    while anyone who hears it has not yet lost its attention, as its attention tweak says
    (`m_bAlarmsKeepRingingUntilNPCsLoseAttention`: a suspecting guard's, while above turning
    to look, `m_AlarmsKeepRingingAttentionLevel`). Before, a bell stopped as soon as no one was
    fighting, a few seconds after it started when the guards were only searching. A bell rung
    near searching overseers (`ring`, a test command) now rings 37 s, until they give up.
    "Who hears it" (its noise's 60 m) is our reading.
  - Its spawners far enough from Corvo (`m_fSpawnerMinDistFromPlayer`) come first.
- **Losing Corvo.** A guard in a fight who can't see him gives up for a search when its attention
  leaks below busted's stop. A search lasts while its attention holds above investigating's stop
  (a dozen seconds unsuspecting, half a minute and more suspecting), not a fixed time.
  Each brain now rolls each level's stop once, within the tweak's `m_fStoppingVariance`
  (0.025 either side), as roshan's r614/blink research decoded the attention process. Before,
  every guard gave up at exactly the same value, so a group searching together all stood down
  in the same frame.
- **No bust at an empty spot.** A rise to busted is refused while Corvo is neither seen nor
  touching, if it is within `m_fMinRangeToUnsightedBustedProxy` (2.5 m) of where it believes he
  is and he is farther from there: its attention is held at busted's start, investigating (the
  busted check, as roshan's r614/blink research decoded it). Before, a noise that may bust (a
  civilian's danger sound, `Twk_Attn_Default_Neutral`'s `DALFI_Busted`) landing beside a
  character had it fight thin air where the bottle broke.
- **Talking, they see less.** A character in a conversation the scripts play (its speaker, a
  one-shot's own speaker and the others it names, `m_MeSpeaker`, `m_OtherSpeakers`) sees with
  its pawn's in-conversation vision (`m_pVisionTweak_InConversation`: `Twk_Vision_Default_InConvo`,
  its focused cone 35 degrees to 30 m and its side vision 120 degrees to 15 m, against 45 to
  35 m and 160 to 17 m), as roshan's r614/blink research decoded the vision component's choice.
  Its attention leaks at `m_fAttentionLeakRate_InConvo` (a guard's 0.05 a second, twice its
  0.025). Before, guards chatting saw and remembered as much as those on watch, so creeping
  past a conversation was no easier than past a sentry.
- **Searching.** An investigating or searching guard runs to danger, a cry for help, an alarm, a
  death rattle, a body or a sighting (`TweaksBehavior_Search_Default`'s `m_bShouldRun`) and
  walks to the rest, at 0.8 of its pace (`SearchSword` / `SearchEmpty`).
- **A fight spreads.** A guard starting to fight carries to its allies within
  `m_fGroupDistance` (10 m): those who see it join it (`SeeAllyCombat` may reach busted); the
  others' attention rises as their attention tweak says (`m_IncreaseForAllyCombatTarget`),
  never to busted, and they come to look. Before, it rose by 1 for everyone. Now an
  unsuspecting guard's rises by 1 to at least investigating, but a suspecting one's only to
  investigating (`Twk_Attn_Guard_Suspecting` keeps its own, with no amount). An ally seen
  searching or panicking raises it as its tweak's `m_IncreaseForAllySearchTarget` and
  `_AllyPanicTarget` say (unsuspecting: to turning to look; suspecting: to investigating), as the
  rewrite had written them out by hand before.
- **The blade's sweep.** Corvo's swing meets everyone in its reach, each once
  (`m_AlreadyHitActors`): the nearest takes the blow as chosen (an assassination, a finisher,
  the blades locking, a parry or the cut), the others its cut, unless they parry it.
  Its reach is the sword's `m_fMaxContextRange` (210 uu) grown by `m_fRayScalePercent` (0.5) of the
  speed factor `1 + clamp((v - m_fMinSpeedRayScale) x m_fRaySpeedScale, 0, m_fRaySpeedScale_Max)`
  (his combat tweak's 400 uu/s, 0.005, 1.5) along his facing, as roshan's r614/blink research
  decoded the range test (0x00C0A060, 0x00AB2050): 283.5 uu sprinting at 540; before, it grew
  evenly with any speed, reaching 2.7 m at a run. Each rat in the cut is missed at the sword's
  `m_fChanceToMissRats` (0.3); before, none escaped it.
- **Open to a finisher.** A fighter is open while a clip it plays says so
  (`DisNotify_VulnerableRange`, now cooked: its window, and `m_fExtraTime` more where
  `m_bUseExtraTime`). Killable (`eDisVulnerabilityType_Killable`): through its hit reactions
  (`Sword_HitFront_*`, 2 s), a hurt leg, its panic and the recovery from it, a lost parry
  (`Sword_Ready_ParryLost_*`), a lost blade lock (`Sword_Versus_MediumLose`, `_Stun_In`), being
  eaten by rats (`Sword_SwarmAttack_Loop`) and Wind Blast's stagger: Corvo's blow then is a
  finisher. Off balance (`_OffBalance`): stepping aside (`Sword_SideStep_*`) and flinching from a
  small hit (`ADD_Generic_SmallHit_*`): it can be choked. Before, only our own stagger timer
  after Corvo's parry left it open, so a guard reeling from his first cut took a plain blow from
  the second. Its type's `DisDLC06Tweaks_VulnerabilityEx` still says whether it can be (a saw
  butcher can't).
- **Attackers.** At most `m_InnerSkirmishCaps` blades come at Corvo at once: 1 on easy, 2 on
  normal, 3 on hard and very hard.
  - Each fighter strikes in flurries of 2-3 blows, then recovers its stamina for 4-5 s
    (`DisAISubProcessManageAttacks`).
  - Its aggression is rolled anew each fight, regained at 0.1 a second and drops 0.5 when it is
    hurt. Low aggression stretches its moves' cooldowns, up to twice as long.
- **Assassinations.**
  - An assassination reaches its context's `m_fMaxContextRange` (275 uu), grown with Corvo's speed
    along his facing by its `m_fRayScalePercent` (1.25) of the sword's speed factor, and comes from any
    side. The target's awareness must be one the table allows (unaware, surprised, suspicious,
    begging): not fighting him, fleeing or choked, and not running. Before, 2.75 m at any speed.
  - A drop assassination needs only a fall: no speed floor, the target no more than
    `m_fMaxDropDistToTarget` (350 uu) below and within its context's reach of his eye (250 uu, grown
    by 2.0 of the speed factor), checked every moment the button is held, its awareness gated as an
    assassination's (`DisItemContext_DropAssassinate`, 0x00C09A50, as roshan's r614/blink research
    decoded it). Before, within 1.6 m across of his feet, whatever the target knew of him.
- **The knocked out can be killed** where they lie, by a blade, bolt, shot, blast, fire or the
  rats, and it counts as a kill. Rats eat knocked-out bodies too.
- **Armour.** The Improved Armor upgrade takes its whole `DamageReduction` (5) off each blow, shot
  or blast, never below 1. Bites, electricity and the plague go round it.
- **The guns load and reload.**
  - The pistol's magazine holds `1 + MagazineBonus` rounds (up to 4 with the magazine upgrades);
    the crossbow holds one bolt. Another ammunition must be loaded first. Each magazine upgrade's
    bonus is its total (1, 2, 3: "Adds another bullet to the magazine. (Total 3)"), so only the
    latest counts, the earlier given way to it (`m_RevertedUpgrades`); before, they were added
    up, and with all three the pistol fired 7 rounds between reloads (a map started after the
    second's purchase, 4 instead of 3).
  - Emptied, a gun reloads after its fire action (0.4 s), playing the original's clips and sound:
    the pistol in 0.426 + 0.75 / `ReloadSpeed` + 0.302 s, the crossbow in 1.3 s.
  - `FastReload` replaces that with its own quick action: the pistol's second upgrade 1 s, the
    crossbow's 0.3 s. With its reload upgrade the crossbow's shot reloads as it goes
    (`m_FireReloadFastCrossbow`: `Crossbow_Fire_FastReload` at its 1.5 rate, no rapid reload
    played over it).
  - The guns move in the hand: each is its own rig with its own clips, played with the hand's
    (the pistol's hammer falls as it fires and its fast reload plays, `CorvoGun_as`; the
    crossbow plays the hand's shot, reloads and zoomed shot by the same names, `Crossbow_as`,
    and rests loaded or, with no bolts left, empty: `Crossbow_Idle`, `Crossbow_OutOfAmmo_Idle`).
    The bolt it's loaded with sits on its `Bolt_Socket` (`m_ArrowSocketName`: a bolt, a sleep
    dart or an incendiary one, as selected), gone from the shot until a reload brings the next
    in on its `Bolt_Reload_Socket`, and not there with none left. With the fast reload the next bolt
    shows 0.183 s into `Crossbow_Fire_FastReload` (its `DisNotify_ShowArrowHighRes`; before, 0.25 s).
  - A shot jolts the sword hand too, when it's doing nothing else (the pistol's and crossbow's
    `m_SwordhandReaction` / `_Sneaking`: their `PistolReaction` / `CrossbowReaction` states,
    `Sword_Ready_GunshotReaction`, `Sword_Sneak_GunshotReaction` crouched); before, it held still.
  - Their upgrades show on them (`DisTweaks_Upgrade.m_pAttachMesh`): the pistol's sights,
    loaders and drums (the cylinder its own, each magazine's drum replacing the last as
    `m_RevertedUpgrades` has it, none with explosive rounds loaded:
    `m_RevertedUpgradesForExplosive`), the crossbow's scope, limbs and winder. A magazine's drum
    is its own rig (`Gun_mag_regular_2`, the upgrades' `CorvoGun_Mag_as`): its rounds sit in it
    as many as the magazine holds beyond the one in the chamber (`CorvoGun_Mag_Ammo0` to `3`),
    one turns out of it with each shot (`CorvoGun_Mag_3to2`, `2to1`, `1to0`, at the hand's fire
    clip's time), and the reload fills it (`CorvoGun_Mag_0to3`, `0to2`, `0to1` with the reload's
    first stage). Before, the drum was a still mesh, its rounds always all there.
  - Corvo's folding sword is its own rig too (`Wpn_PlySword01`, `PlySword_Anim_as`): its blade
    snaps out and folds away with the arms' draws and sheathings of the same names (quick or
    not, standing or sneaking, and the first time he takes it up), open in his hand otherwise.
  - The Heart beats in his hand: its own rig (`Heart.Heart`, `Heart_as`) plays the looping
    `Heart_Beat` its own anim tree plays (`Heart_at`). Its set holds its `Root_jnt` turned
    130 degrees through every clip, which the Heart's place in the hand already has at rest:
    the beat alone is played.
- **What characters wear.** Hats and masks are drawn on their sockets (`m_HatMeshes`,
  `m_MaskMeshes`), worn at `m_RandomAccessoryInfo`'s chance, one picked by `m_fRandomChance`. So is
  armour (`m_PotentialNPCArmor`: city and elite guards' helmets, caps), as its dropped item's mesh.
  - Each character rolls once, the same for the same spawner. Most maps' guards now wear their
    helmets.
  - Characters pick one of their type's heads (`m_RandomHeadMeshes`, by `m_fRandomChance`; 43
    types have more than one). Each head's slots, and the body's (`m_BodyVariationMaterials`),
    may take another material: one roll per slot, the first option whose running sum of chances
    passes it, chances not normalized (a lone 0.5 option, half the time). 251 types vary a
    head material and 174 a body one.
  - Armour comes off to its `m_DamageTypesThatKnockOff`: a bullet or bolt to the head, Wind Blast
    or a flare anywhere. It falls away and stays off after a load.
  - It also falls where its wearer's clip says (`DisNotify_DropArmor`, now cooked: the
    beheading finishers, `Generic_Fatality_Behead_*_Slave`, fling the helmet back and aside at
    `m_DropVelocity`, 4.5 m/s; the other fatalities and the fast deaths,
    `Generic_DeathFast_*_DownUp`, let it drop), all of it (`eDisWhichArmorToDrop_All_Equipped`)
    or its head's or body's (`_ByRegion`). Before, a beheaded guard's helmet stayed on.
    (`npcclip CLIP [NAME]`, a test command, plays a clip on a character: a `_Slave` one as its
    death.)
  - While worn, armour takes the blows it lists (`m_DamageTypesToAbsorb`) on its region from its
    side (`m_ProtectedBodyRegion`, `m_ProtectedSide`), as roshan's r614/blink research decoded
    the filter: an overseer's mask a bolt, a sleep dart or a bullet in the face from the front,
    the music box overseer's armour anything to the chest from the front. Such a hit does no
    harm and puts no one to sleep, but the wearer knows it was struck and turns on Corvo.
  - Severed limbs and dismemberment pieces keep the materials the character was given, as does a
    character the scripts undress.
- **Movement.**
  - His body is the original's cylinder, his feet kept where they are as it changes:
    - Standing it is radius 35 uu and `CollisionHeight` 87.5, 1.75 m tall. Sneaking it is
      `Twk_Pawn_Corvo`'s `m_fSneakHeight` 65 (1.30 m). Crawling it is `m_fCrouchHeight` 33
      (0.66 m). It used to be a 1.80 m capsule and a single 1.00 m crouch.
    - His eye is his first-person mesh's `camera_jnt`, which keeps its place on the cylinder: 77.5 uu
      above its centre, 1.65 m above his feet standing (as measured on the original by roshan's
      r614/blink research), 1.425 m sneaking. The camera is kept under what is above him, and
      eased as his body changes (`m_fCamCollisionSmoothSpeed` 12).
    - Sneaking, he crawls where the world brings him lower, as the original's auto-crouch does
      (0x00A68870, decoded from the original for this rewrite). Each tick it sweeps the band
      between a crawl's top and a sneak's 1 m the way he goes (`m_fAutoCrouchTestDistance`), by his
      velocity or, standing, his stick. If that band is blocked, he crawls when a crawl's body gets
      15 cm past the block (`m_fAutoCrouchMinCrawlDepth`), or does so stepped up a quarter of
      `MaxStepHeight` at a time, three times. He keeps crawling while the band ahead stays
      blocked or a sneak doesn't fit, then sneaks again. A slide crawls too (its start sets
      `bWantsToCrouch`), so he slides under what a sneak can't pass. The original's measured drop
      of 61 uu at a slide's start is this crawl.
    - Down by the world rather than by choice (a mantle or a Blink into a space too low to stand,
      or trying to stand without room), he stands by himself once there is room.
  - Starting, stopping, turning and the air follow the original's `CalcVelocity` (0x006ACD50) and
    `physFalling` (0x006BF0E0), as roshan's r614/blink research decoded them:
    - On the ground his velocity turns toward the way he means by `GroundFriction` 8 without
      losing speed. It gains `AccelRate` 2000 uu/s², less by a speed modifier under 1 (1800
      running with the sword), up to his speed.
    - Let go, he brakes by twice the friction in steps of at most 0.03 s and stops under
      12.7 uu/s: from a run, about 0.2 s.
    - In the air, `AirControl` 0.2 of that acceleration counts twice (800 uu/s²). It never pushes
      him past `GroundSpeed` or the speed he already has. Letting go doesn't slow him; a jump
      keeps its run-up.
    - It used to be an invented easing toward his speed, and he slowed in the air when let go.
  - Agility's power jump is one push of `JumpZ_PowerJump` (13 m/s) at the top of a jump, when Jump
    has been held for more than 0.05 s of the rise. It used to be a steady push from unused
    prototype attributes.
  - Mantling: ledges from 0.55 m (1.55 m when falling faster than 10 m/s, none past 20 m/s) to
    2.3 m.
    - The edge is found as the original's `DishonoredMantleEdgeFinderComponent` finds it (as
      roshan's r614/blink research decoded it). Boxes of his radius and `Pawn.CrouchHeight`
      (33 uu half height) are swept every 12 cm up, from just under the least height to the free
      height above his head, reaching 50 cm past his cylinder. The first face within 20 degrees
      of upright and 45 of his facing starts it, the next clear box above is the edge, and its
      top may slope up to 45 degrees. A low wall, a lip, a ledge whose face starts above his
      waist and a railing's bars are all found. A single waist-high line used to miss them, or
      slip between the bars.
  - He steps up and follows the floor down by `MaxStepHeight` 44 uu plus its 2.54 fudge, and
    walks floors up to `WalkableFloorZ`'s 50 degrees, sliding off steeper ones, as the original's
    walking physics does (it used to be 0.42 m and 52 degrees).
    - Up to 1.2 m is an instant step-up; above that a 0.7 s climb to 1.7 m, then 1.033 s.
    - Where only a sneak or a crawl fits, he mantles into it.
    - He mantles only where his whole body fits on top, standing or crouched. A single ray
      upwards used to let him climb into pipes stacked on a wall or a tree over a planter.
    - In the air, Jump alone mantles.
  - Leaning swings the head about a pivot 3.5 m below (2.6 m sneaking, 1.32 m crawling: twice his
    cylinder's height), up to 20 degrees: about 1.2 m sideways standing, 0.89 m and 0.16 m down
    sneaking, as the original was measured (roshan's r614/blink research).
  - Climbing chains at 1.638 m/s. A jump off goes 5.25 m/s the way he looks, with a jump's lift.
    He can grab again after 0.5 s.
  - Blink moves 60 m/s and gives back his velocity at the end: a falling Blink keeps its fall. It
    accepts destinations where only a sneak or a crawl fits, arriving so. A target within his bounds'
    radius (100.5 uu) is no Blink (0x00BFC990).
  - Blink's target is found as the original's (0x00BF5520, as roshan's r614/blink research
    decoded it). A 20 uu box is swept along the view from the camera, looking up no higher than
    the level's vertical reach. A hit nearer than 3 m is tried again from starts a step above
    (by the free headroom), below and to either side. From the hit it backs off half his bounds
    (50.25 uu) at a time until a crawl-high box fits, and it is lifted to at least 87.5 uu above
    the floor. At the end of the Blink the mantle finder runs from any height, so a Blink at a
    ledge climbs it.
- **Weapons.**
  - The crossbow's Range upgrade doubles its bolts' speed.
  - Bolts double on the head or torso of someone not fighting Corvo, and do at most 15 to a limb.
    A head shot that kills outright (`m_bKillOnHeadshot`) sounds its stinger, the bolt's and the
    pistol ball's `m_pInstaKillSound` (`Snd_UI_One_Shot_Kill`); before, it fell silent.
  - An incendiary bolt does 50, never killing outright, and sets its target alight 0.5 s later.
    It burns flailing in the flames with its own clip (`DisNPCAnim_Immolate`:
    `Generic_Immolation`) rather than falling as from a blow (the bolt's damage type,
    `DisDamageType_Arrow_Flare`: `m_bPutToFire`, `m_bCannotKillNPC`, no hit reaction).
    - It burns that clip through, as its notifies say (now cooked): at 1.05 s its skin is
      charred (`DisNotify_ReplaceMaterials`: `Vfx_GamePlay.SpittingFire.Immolation_INST`), its
      fire (`Fire_Amount`) rising to 1 over 0.5 s (`DisNotify_PawnMaterialParam`) and dying
      back over 1.25 s as the clip ends (its `m_EndScalarParameterInterpArray`). It goes limp at
      the clip's `DishonoredNotify_Ragdoll` (6.78 s) and lies there, a charred body, kept so by
      saves. Before, it was burnt to ash and gone in 1.5 s, which the clip's data doesn't do
      (it has no `DisNotify_Destroy`, as the wall of light's `Generic_Electrified` does, and
      `Immolation_INST` has no opacity). It can't be picked up or pulled while it burns.
    - A clip's effects (`AnimNotify_PlayParticleEffect`) now play as long as their systems do
      (their emitters' `EmitterDelay`, `EmitterDuration` and `EmitterLoops`): the burning man's
      flames on his limbs (`ps_immolation`, `ps_immolation_spine`) 8 to 10 s, through his fall.
      Before, every one was cut off after 3 s, so he stopped burning halfway through his clip.
  - Grenades bounce the original's way: floors and walls lose different amounts, bodies almost all.
    The fuse runs out whatever they hit, and a sticky grenade does 75 more to whoever it is stuck
    to. A sticky grenade sinks 5 cm into what it sticks to; on a wall it goes off just out of it.
    Someone it sticks to flails at it (`Generic_StickyWeapon`), standing for it.
  - The Spring Razor kills everyone in a 2.5 m cylinder along its surface's normal and in its
    sight; the Spring Razor upgrade doubles the radius. Corvo caught in it takes 50
    (`m_ImmuneNPCDamage`; the characters' `m_NonNPCDamage` 5 comes with the cut). A blast sets it
    off 0.75 s later.
    It is set down where his hand lays it, 0.2 s into his clip (`Gadgets_SpringRazor_Deploy`'s
    `DisNotify_PlaceSpringRazor`), on the surface his view then meets; Daud's mines likewise. Before,
    it was set down the moment he pressed, before his hand had moved.
  - The blade reaches 2.1 m, growing to 2.835 m at a full sprint.
  - Thrown props fly at `ThrowStrength` whatever their weight, without his own speed. A dropped
    one is let go with no speed of its own, and damage taken drops it. Held, it sits where the
    empty hands' tick puts it: its origin `box.min.x + box.max.x + 100` uu along the view and
    `box.min.z + box.max.z + 70 - m_fShowMovableHeight` (75 tiny, 90 else) below the eye,
    turned as the view is.
- **Powers.**
  - Wind Blast sends the grenades in its cone back.
  - Possession takes 1.1 s (`m_IntroDuration`) before he has control. During Bend Time,
    possessing at level 2 extends it by 4 s.
  - A rat's bite slows him 40 % for a second.
- **Shooting contexts.** Each firearm or bow fires by its own context (`DisTweaks_NPCFireGun`,
  `DisTweaks_NPCFireBow`), cooked with the character: its reach, the angle off its facing it
  fires within, and its cooldowns at Corvo within reach and out of it. The officers' pistol:
  2.5-30 m, 25 degrees, every 1-2 s either way (it had been 10-20 s within reach). A tallboy's
  bow: 4-45 m, 40 degrees, every 1-3 s. An assassin's wrist bow: 2.5-30 m, 25 degrees, 3-6 s
  (2-5 s out of reach). Accuracy falls from `m_MaxAccuracy` to `m_MinAccuracy` across the reach.
- **Taunts.** A guard whose weapon has a taunt (`DisTweaks_NPCTaunt`: an officer's, 6.5-30 m,
  within 45 degrees, every 45-60 s and 20-30 s with Corvo out of reach) plays one of its
  `Sword_TauntA/B/C` gestures at him and stands for it; the clip cues its line
  (`COMBAT_TAUNT_WITH_GESTURE`), so that line no longer comes as a random bark. A taunt due waits
  for the pistol to be put away. One whose taunt breaks off when its conditions fail
  (`m_bAbortIfConditionsInvalidate`, as most fighters' weapons have it) stops it
  once it has gone on half a second (`m_fAbortMinCommitTime`). It stops if Corvo comes within
  4 m or goes beyond 32 m (`m_AbortContextRange`), leaves its 90 degrees, or a danger zone pushes
  it (the check 0x00C27B70).
- **Striking under a hideout.** With Corvo under a table or a bed (`DisHideoutVolume`), a guard who
  saw him go there comes to its way in (`DisHideoutAccessPoint`) and strikes under it. With the
  blade it plays `Sword_Attack_UnderTable` (`DisTweaks_NPCAttackUnder`): every stab its clip
  marks (an officer's two, a watchman's four), which can't be blocked, parried or locked. With an
  officer's pistol (`DisTweaks_NPCAttackUnder_Gun`, every 10-20 s) it plays
  `Sword_Gun_AttackUnderTable`, crouching to fire its two shots under. Beside him it keeps hold of
  him, unseen; the blade pauses 1-2 s between strikes (its tweak sets no cooldown). The volumes
  are half-metre slabs on the floor, so the low part of his body counts as inside. Clips now
  keep all their attack zones and shots (`DishonoredNotify_FireProjectile`). Script: `hideout`.
- **Guards with pistols** aim before they shoot: the shot comes 0.75-1.25 s after they start, and
  they give up once he is out of sight for a moment. Within reach of their blades they only start
  from a standstill.
  - The officers' pistol (`Twk_Inv_PistolEliteGuard`'s `Wpn_EliteGun`) hangs in its holster
    across the chest (`HolsterGun`). To shoot they draw it into the left hand (`Sword_Gun_Draw`,
    0.67 s), aim (`Sword_Gun_Idle`), fire (`Sword_Gun_Fire`, 1 s), reload after each shot
    (`Sword_Gun_Reload`, 1.27 s, its sound and its `DisNotify_ReloadAmmo`: the original's
    `DisAIPistolState_Reloading`; no shot before it ends) and put it back
    (`Sword_Gun_Undraw`, 1 s), standing for the shot; with the next shot at Corvo out of reach
    due, the gun stays up. Moving, struck or downed, it goes straight back. Aimed and firing,
    the arm follows Corvo: the nine aim offsets (`ADD_Sword_Gun_AimIdle_*`, additive clips) are
    blended by where he is off its facing, 90 degrees each way, and laid over the pose as UE3
    does (each delta after the pose's rotation). `DH_GUN_LOG` logs its steps.
- **Tripwires** are snapped by anyone walking into them, guards too, and by a blast reaching them
  (every damage type's but Wind Blast's, `m_bDontTriggerTripWire`); a snapped wire's event fires
  every output ("Tripped" and "Deactivated"). Launchers fire at once, straight at their target.
  Their shot's direct hit wounds (10) before the explosive one bursts 10 uu back along its way.
  A launcher's `Interact` disarms it if armed and gives its ammunition if still on it, fired or
  not, as much as Corvo can carry, once anything was taken.
- **The interface.** The health and mana gauges show for 8 s after a change; a keyhole needs Use
  held 0.3 s. The screen fades to black over 0.2 s and the keyhole's view comes up at 0.3 s;
  leaving fades back from black over 0.3 s.
- **The slide.** Crouching while sprinting at 4 m/s or more slides. The speed eases to the
  sneaking speed over 1.1 s along the way it began. It ends early if that way turns more than 25°,
  or when let go after 0.55 s. The arms play the slide tree's clips (`Ply_Player_Slide_at`): in,
  held in its loop, then out to a sprint or a sneak (`Sword_SlideIn`, `_SlideLoop`,
  `_SlideOutSprint`, `_SlideOutSneak`; empty-handed, `Empty_Slide*`). Sliding into someone does
  them no harm (`m_SlideDamageInfo`: 0 to characters) but has them stumble, their strong
  reaction by the side he came from (as roshan's r614/blink research read the slide's), once a
  slide. Rats keep out of his way while he slides (`m_bSlideRepulsesRats`, within
  `m_fSlideRatRepulseRadius`, 2.5 m, as a rat repulsor's ring); before, he slid through them.

## Parity audit status

- Security device snapshots now retain pylon charging/firing, alarm ringing,
  cooldowns and guards' alarm-approach timers by stable device index. Approach timers
  belong to the level's device state instead of a system-local map that survived
  reloads. Older saves without progress reset these timers. All 100 game tests pass
  (`cache/parity_security_progress_suite.log`), including every phase and legacy
  restoration. Live mid-charge/mid-alarm save checks and the security world-time
  audit remain outstanding.

- Pending scripted tower volleys and control orders now persist in Kismet saves,
  including orders waiting for Bend Time to end. Loading replaces these queues;
  older saves default to empty queues. All 99 tests pass
  (`cache/parity_tower_orders_suite.log`). Live Streets2 testing queued op 336 while
  stopped, preserved its exact target through save/load, then consumed it with one
  logged scripted volley after time resumed (`cache/parity_tower_orders_runtime.log`).

- Tower snapshots now preserve aim, sweep progress, alert/volley state, lost-target
  timer, warning state and tank discovery. Older saves may omit the snapshot.
  Stopped-time presentation refreshes restored heads and beams while AI decisions
  and scripted orders remain suspended. All 98 tests pass
  (`cache/parity_tower_state_suite.log`), including restoration of a partial attack
  and frozen head/beam transforms. A live Streets2 save/load retained both towers'
  exploration states and all three flying arrows exactly
  (`cache/parity_tower_state_runtime.log`). Live mid-attack campaign coverage remains
  outstanding; the partial-attack restoration check is a system-level regression.

- Watchtower arrows now survive save/load with position, velocity, gravity,
  remaining lifetime and tower association; restored trails follow the new entities
  for their remaining lifetime. The optional field preserves older-save loading.
  All 98 tests pass (`cache/parity_tower_arrow_save_suite.log`), including duplicate
  prevention, stopped-time stability, resumed trajectories and empty snapshots.
  A live Streets2 volley (Kismet op 336 after the arrival cinematic) produced three
  arrows that were stopped with Bend Time and restored exactly across save/load
  (`cache/parity_tower_arrow_save_runtime.log`). Tower AI state itself still resets
  on loading and needs a separate persistence audit.

- Watchtower searchlight obstruction and target visibility now include movable
  prop colliders and exclude trigger sensors. The tower-system regression places
  solid cover between lamp and player: both prop and world groups prevent alert,
  while converting the cover to a sensor permits detection. All 97 game tests
  pass (`cache/parity_tower_cover_suite.log`).

- Watchtower AI now shares the arrows' world-time clock. Stopped time suspends
  detection, rotation, attack decisions and consumption of scripted volley orders;
  slow time scales sweep and attack timers. A runtime-system regression verifies
  a due attack stays pending while stopped, fires once on resume, pauses again
  without consuming another shot, and sweeps at quarter speed under quarter-time.
  All 97 game tests pass (`cache/parity_tower_clock_suite.log`). Scripted-volley
  retention follows the same early return but still needs live campaign coverage.

- Watchtower arrows now resolve the nearest character or world/prop contact instead
  of prioritizing every wall hit over characters and guessing a midpoint. Player
  capsules follow crouch state, downed NPCs are excluded, and sensors are ignored.
  High-speed regressions cover both hit orders, both cover groups, triggers and
  standing/crouched trajectories. All 96 tests pass
  (`cache/parity_tower_projectile_suite.log`).

- The trap-clip audit found an authored mismatch: prison-sewer launcher meshes
  have `Root_trap_jnt`/`launcher_jnt`, while `TripodTrap_Fire` addresses seven other
  bones. The cooker now retains source names when no complete reference rig fits,
  preserving timelines/notifies instead of dropping those clips. Zero-track clips
  also survive (`TripodTrap_Defuse`). Scene version 103 and animation-layout v3
  invalidate old caches. Four cooker and 95 game tests pass
  (`cache/parity_trap_animation_suite.log`). Automatic recooking produced both clips;
  a stopped-time runtime save/load retained launcher 0's `TripodTrap_Fire` cursor
  exactly (`cache/parity_trap_animation_runtime.log`,
  `cache/parity_trap_animation_audit.log`). Unmatched bones remain unbound; this does
  not establish original visual motion for that mismatched device.

- Trap saves now retain launcher firing progress, triggered/disarmed state,
  animation cursor/rate/sound settings and in-flight darts. Dart source colliders
  remap by trap index; trails use the remaining lifetime. The optional snapshot
  follows legacy trap-log restoration. All 95 tests pass
  (`cache/parity_trap_save_suite.log`). Prison-sewer launcher 0 retained its queued
  zero-time firing state through a stopped-time save/load, then fired once after
  time resumed (`cache/parity_trap_save_runtime.log`,
  `cache/parity_trap_resume_runtime.log`). These live trap snapshots had no active
  animation clips; their animation bindings still need investigation.

- Trap skeletons now use the world-time clock. Launchers retain queued orders but
  do not advance firing timers or emit even zero-delay shots while stopped. A
  regression verifies the queued shot fires exactly once on half-speed resumption;
  all 94 tests pass (`cache/parity_trap_time_suite.log`).

- Trap disarming now requires active gameplay and an unobstructed ray to the
  launcher. World and movable cover block interaction; trigger sensors and the
  launcher's own collider do not. A system regression covers paused input, death,
  both cover groups and successful sensor-only access. All 93 tests pass
  (`cache/parity_trap_interaction_suite.log`).

- Trap darts now resolve capsule hits and solid world/prop impacts in travel order,
  use Corvo's current stance, and exclude their source launcher and trigger sensors.
  Explosive shots detonate at the first contact rather than a guessed midpoint.
  The high-speed gameplay regression covers both cover groups, standing/crouching,
  low shots and blast placement on the near side of cover. All 92 tests pass
  (`cache/parity_trap_projectile_suite.log`).

- Krust sight now checks movable props as well as world cover, excluding trigger
  sensors and its own shell. The perception-system regression verifies an unaware
  krust remains ambient behind either cover group, then becomes aggressive when
  the barrier becomes a sensor. All 91 tests pass (`cache/parity_krust_sight_suite.log`).

- Krust snapshots now preserve health, AI/animation state, reaction/visibility/
  proximity timers, volley progress, fired flag and scripted targets. Restoration
  follows the legacy death/pearl log and precedes possession restoration; older
  snapshots retain the previous loading path. A regression preserves wounds and
  a fired animation frame without duplicating its projectile/effects. All 90 tests
  pass (`cache/parity_krust_state_suite.log`). A stopped-time Hound Pits save/load
  restored all fields and animation cursors of all three krusts exactly
  (`cache/parity_krust_state_runtime.log`).

- Unpossessed krusts now update their animation clocks before returning on zero
  world delta, preventing state transitions and new volleys during Bend Time.
  A regression retains a scripted target while stopped and starts its volley only
  when half-speed world time resumes. All 89 tests pass
  (`cache/parity_krust_freeze_suite.log`).

- Acid-projectile saves now retain position, velocity, gravity, damage and remaining
  lifetime; the source shell remaps by krust index and its trail restarts with the
  remaining duration. Empty snapshots clear stale projectiles; the field is optional
  for older saves. All 88 tests pass (`cache/parity_spit_save_suite.log`). A live
  Hound Pits shot was captured from krust 1, then a generated isolated fixture enabled
  stopped time in that snapshot; loading and saving again preserved every projectile
  field exactly (`cache/parity_spit_save_runtime.log`,
  `cache/parity_spit_frozen_restore_runtime.log`).

- River-krust acid projectiles now resolve capsule entry distances against the
  first world/prop impact instead of checking characters before cover. NPC hits
  use nearest entry, and impact effects use the actual contact point. The source
  shell and trigger sensors are excluded. High-speed physics regressions verify
  cover wins over a farther player within one frame and an unobstructed shot still
  deals damage. All 87 tests pass (`cache/parity_spit_cover_suite.log`).
  Player capsule testing now follows crouch state. The gameplay regression verifies
  one trajectory hits standing Corvo but clears him after crouching, while a lower
  shot still damages him; all 87 tests pass (`cache/parity_spit_stance_suite.log`).

- Possessed river krusts now ignore paused menu input and reset their animation
  clock to Corvo's rate, clearing a stale frozen state from Bend Time. A gameplay
  regression verifies menu clicks do not queue firing, unpause alone does not fire,
  and a fresh gameplay click does. All 85 tests pass
  (`cache/parity_krust_input_suite.log`).

- River-krust blasts now measure range to the shell collider and check world/prop
  cover, ignoring the target's own shell and trigger sensors. Combat death and
  dead-log restoration remove possession eligibility. Regression coverage includes
  an offset actor origin, both cover groups, sensor conversion and dead restoration;
  all 84 tests pass (`cache/parity_krust_blast_suite.log`).

- Hagfish explosion damage now checks solid world/prop cover, matching bite and
  feeding visibility. Regression blasts leave covered fish alive, then kill them
  through the same collider when it becomes a trigger sensor, removing dead hosts
  and strike targets. All 83 tests pass (`cache/parity_fish_blast_suite.log`).

- Hagfish saves now retain transforms, home/goal, velocity, bite cooldown, attack/
  feeding/death state and animation cursor/rate. Shared corpse-feeding progress uses
  stable NPC spawners and restores after NPCs; possession restores afterward. Fish
  absent from a snapshot stay absent, and dead fish cannot be possessed or struck
  again. The optional field preserves older-save loading. All 82 tests pass
  (`cache/parity_fish_save_suite.log`). Boyle runtime restored all 19 fish exactly
  under Bend Time, including six explosion-killed fish (IDs 0/1/7/14/15/16), then
  verified those six remained absent after their death timers elapsed and a second
  save/load retained the other 13 (`cache/parity_fish_restore_runtime.log`,
  `cache/parity_fish_despawn_runtime.log`). The initial combined build/runtime
  command timed out after restoring; the direct-executable checks completed.

- Hagfish animation clocks now update before the stopped-time/level-data early
  returns, so Bend Time freezes both AI and skeletal playback. Possessed fish and
  rats use Corvo's animation clock instead of retaining a previously frozen world
  clock; releasing them reapplies the world rate. Regressions cover stopped/slowed
  time, possession/release, culling freeze removal and zero-delta load frames.
  All 81 tests pass (`cache/parity_creature_clocks_suite.log`).

- Wild/summoned swarm centres and individual rats now sweep a small ground-level
  volume against world and movable cover before moving. Thin obstacles cannot be
  crossed between frames; sensors neither obstruct travel nor provide ground support.
  The physics regression checks world/prop cover, removal, sensors and a supporting
  floor. All 77 tests pass (`cache/parity_rat_movement_suite.log`). A live Streets1
  level-two swarm still approaches and attacks after the boat intro
  (`cache/parity_rat_movement_runtime.log`, `cache/shots/parity_rat_cover_movement.png`).
  Collision response now slides the remaining horizontal movement along cover and
  sweeps again at corners. Tests cover rotated walls, world/prop corners, separating
  from initial overlap and zero movement; all 78 tests pass
  (`cache/parity_rat_sliding_suite.log`). Obstacle-routing and exact original crowd
  behaviour remain outstanding.
  Targeting and rat-damage cover checks now also ignore trigger sensors, matching
  movement. A gameplay regression keeps a rat alive behind solid cover, then
  confirms the same strike kills it when that collider becomes a sensor; all 79
  tests pass (`cache/parity_rat_sensor_suite.log`).
  Bend Time now also freezes swarm decisions and rat animation selection; the
  per-rat movement pattern uses its saved world-time age instead of unscaled time.
  A live stopped-time run saved all 18 swarms twice one second apart, including a
  55-rat summoned swarm: the entire swarm snapshots matched exactly
  (`cache/parity_rat_time_runtime.log`). Tests verify no target acquisition while
  stopped and movement/animation resuming at half speed; all 80 tests pass
  (`cache/parity_rat_time_suite.log`).

- Full-body cinematic, carrying and swimming poses now suppress the powers/ranged
  overlay and held weapons. Normal equipment visibility returns afterward.
  Boyle mid-ride and post-arrival captures verify scene-hand priority and recovery
  (`cache/shots/parity_scene_hands{,_released}.png`); carrying with Crossbow selected
  hides the weapon and throwing restores it (`cache/shots/parity_carry_overlay_{suppressed,released}.png`).
  All 75 game tests pass (`cache/parity_fullbody_overlay_suite.log`).

- Fixed cooker ordering that silently skipped player cinematic animation sets:
  scene bindings are now collected after `cook_props` creates `player_arms`.
  Scene version 102 triggers automatic recooking. Boyle's player rig now includes
  `Ply_SC_Generic` with `SC_boat` and `SC_boat_Out`; the exit clip contains cooked
  root movement [0.6112, 0.4527, -2.2051] metres. All 3 cooker and 74 game tests
  pass (`cache/parity_player_scene_cook_suite.log`). The initial runtime fell into
  water after arrival; subsequent source inspection showed no enabled root-snap
  flag on Boyle's player group, so forcing `SC_boat_Out` was not justified.
  The actual support failure was the ignored `Boat_Attach` prop socket.
  (`cache/parity_boat_player_runtime.log`, `cache/parity_boat_animation_audit.log`).

- Hagfish now require unobstructed water to acquire swimmers/corpses and retain
  feeding targets. World geometry and movable cover also block swimming; trigger
  sensors do not. The physics regression covers thin world/prop barriers within
  bite range, removal and sensors; all 72 tests pass (`cache/parity_fish_cover_suite.log`).
  Open-water bites still occurred after Boyle's arrival finished
  (`cache/parity_fish_open_water.log`). An earlier arrival save/load capture showed
  a displaced seated NPC (`cache/shots/parity_fish_cover_runtime.png`); cinematic
  actor restoration was subsequently traced to applying boat movement twice.
  Passenger snapshots now retain their pre-ride transform, remap it to the restored
  NPC and install it before Matinee playback. NPC 17's base survived loading exactly;
  Samuel remains seated beside Corvo in `cache/shots/parity_ride_{before,after}.png`.
  All 73 tests pass, including a translated/rotated vehicle regression
  (`cache/parity_ride_restore_runtime.log`, `cache/parity_ride_restore_suite.log`).
  Player ride saves now likewise retain the active operation and pre-ride transform.
  Boyle operation 1281 retained that matrix exactly across loading and cleared the
  ride state after completion; all 74 tests pass (`cache/parity_player_ride_suite.log`).
  The cached-map audit found no player Attach groups without explicit stage marks;
  the no-mark fallback has a synthetic regression. Older mid-ride snapshots lack
  these optional bases. The completion capture (`cache/shots/parity_ride_completed.png`)
  showed Corvo in the water beside the boat. Prop rigs now expose named bones and
  sockets to bound prop attachments, aligning the collision model with the boat.
  Multiple platform writes are coalesced to frame endpoints, and scripted riding
  suppresses additional platform carrying. The updated run includes mid-ride
  save/load and ends grounded on the boat beside the dock, with stable facing
  (`cache/shots/parity_boat_socket_{ride,end}.png`). All 75 tests pass, including
  intermediate platform-transform regression (`cache/parity_boat_socket_suite.log`).
  Player/NPC attachments retain the stage-mark path pending capsule-origin handling;
  stretched-animation phase playback and wider cinematic parity remain outstanding.

- Rat/hagfish-consumed corpses now have a distinct persisted state. Loading keeps
  them hidden; carry targeting and guard body-discovery queries exclude them.
  Temporary possession hiding remains separate. In-game Devouring Swarm consumed
  NPCs 35/36, then 40; all three restored hidden and remained consumed in the next
  save (`cache/parity_consumed_body_runtime.log`, `cache/parity_consumed_body_restore.log`).
  All 71 game tests pass. Older saves without the optional consumed flag still load,
  but cannot recover consumption information they never recorded.

- Corpse feeding now requires `m_EatRequiredRatCount` rats (original default five),
  for both wild and summoned swarms. Falling below the minimum clears partial
  feeding progress. Wild spawner overrides and summoned power-level overrides are
  respected. All 70 tests pass (`cache/parity_wild_rat_tweaks.log`,
  `cache/parity_rat_feeding_suite.log`). Wild feeding now also reads each spawner's
  startup/per-limb timings: the map audit found 414 common 4s/2.5s pairs, one prison
  sewer 10s/2.5s override, and three class-default 2s/1.85s pairs. All 71 game tests
  pass (`cache/parity_wild_feeding_timing_suite.log`). Rats now eat a body as the
  original's eat loop does (roshan's r614/blink research): after the start-up, one limb per
  `m_fEatPerLimbDuration` from `SLInfo_Default`'s six (from a start of the body's own, round
  the limbs, the chest last), each gone from the body with its rat gibs (`m_bUseWhenEaten`:
  `ps_rat_gibs_leg` and the rest), then one more interval consumes it (a wild swarm's default
  2 + 7 x 1.85 s; the Devouring Swarm's 12 s at level 1, 6 s at level 2). Once they're past the
  start-up the body shows as they leave it (`NPC_Body_Eaten.Pwn_eaten`: `Skm_Body_Eaten` and
  `skm_head_eaten`, the original's mesh swap), its meshes bound by bone name to the body's own
  posed bones, its limbs going from it in turn. Fresh corpses now respect `m_fEatStartupDelayAfterKill` (class default
  1s), using wild-spawner and summoned-level settings. A separate world-time death
  clock survives saves, carrying and flight; older saves treat corpses as established.
  Boundary checks cover partial frames, old corpses, overrides and stopped time.
  All 76 tests pass (`cache/parity_feeding_delay_suite.log`). A Streets1 runtime
  save/load preserved NPC 3's death clock (0.2606s before load, 3.3821s after the
  scripted three-second load wait; `cache/parity_feeding_delay_runtime.log`). Exact
  original post-kill animation/FX sequencing remains unverified.

- Wild-rat bites now use the original player stance distances: standing 200cm and
  crouched 60cm, from `Default__DisTweaks_PlayerPawn`, replacing the fixed 1.4m
  cutoff. A gameplay-system test verifies standing bites at 1.7m, no crouched bites
  there, crouched bites at 0.5m, and cooked overrides. All 70 game tests pass
  (`cache/parity_player_rat_tweaks.log`, `cache/parity_rat_stance_suite.log`).
  Scavenger follows the grant roshan's r614/blink research decoded (each ammunition kind of a
  pickup holding more than one round gives one more on a 0.5 roll); Rat Scent's reduction is
  still our reading (the attack distance divided by one plus the charm's attribute).

Full original-game parity has **not** been verified. Current regression coverage includes
62 game release tests, plus isolated-profile gameplay checks for grenade throwback attribution,
explosive save/load, post-load rendering, Vengeance/Sustained Rage timing, surface/body/
mid-air bolt recovery across loading, and ammunition grants at upgraded capacities.
Saves also preserve equipped powers, Dark Vision/Bend Time timers, cooking grenades,
and Blink traversal state; stopped bolts retain their position and lifetime after loading.
Crossbow projectiles use the original 200 m/s base firing speed, per-variant speed
and gravity multipliers, and default world gravity. A stopped-time runtime check
confirmed speeds of 200/140/40 m/s for ordinary/sleep/incendiary bolts.
The keyboard-mapping screen was checked in an isolated profile: rebinding Move Forward
to Z persisted across restarting the game, and Restore Settings returned it to W.
Further runtime checks cover scrolling to Zoom, cancelling key capture, and swapping
Forward/Backward bindings. Capture shows explicit key/cancel instructions; category
changes are blocked during capture or confirmation so Restore Settings cannot be
redirected to another category (covered by a regression test).
Screenshots and runtime logs are under `cache/shots/parity_bindings_*` and
`cache/parity_bindings*_runtime.log`.
Mouse smoothing now discards stale deltas when the weapon wheel or released cursor
suspends mouse-look, when smoothing is disabled, and when the player is replaced.
A system-level regression reproduced and fixed camera movement on resuming with zero
mouse input (`cache/parity_mouse_resume_{before,after,final}.log`).
Paused-menu input no longer consumes elixirs. A regression reproduced both R/T leaks;
runtime verification retained 10 health and two health elixirs while paused, then a
fresh R press after resuming restored health to 50 and consumed one elixir.
Evidence: `cache/parity_elixir_pause_{before,after,runtime}.log`.
World pickup/door use, body handling, and held prop/grenade interaction also reject
paused input. A runtime before/after check reproduced F eating food through the pause
menu and verified the fix. A held grenade stayed in hand during a paused attack click,
then threw normally on a fresh click after resuming. Evidence:
`cache/parity_pickup_pause_{before,after}.log` and `cache/parity_grenade_pause_runtime.log`.
The pause guard also covers bolt recovery, whale-oil insertion, keyhole input,
weapon shortcuts and grenade cooking. Releasing a cooking grenade's button while
paused now retains it in hand until gameplay resumes. Runtime snapshots verified
0.219 seconds of cooking and no projectile while paused, followed by a normal throw
after resuming (`cache/parity_cooking_pause_runtime.log`).
Player movement, mouse-look and mantle input also honor pause. Runtime before/after
checks reproduced C changing stance/capsule height in the pause menu, then verified
standing was retained until a fresh crouch press after resuming. Evidence:
`cache/parity_stance_pause_{before,after}.log` and `cache/parity_player_pause_tests.log`.
Melee input and blade-lock presses now honor pause as well. A system-level regression
reproduced release of a chokehold from menu input, then verified the hold remains
intact while paused and releases after resuming (`cache/parity_choke_pause_before.log`,
`cache/parity_combat_pause_tests.log`).
Power input also honors pause, cancelling a pending Blink aim and hiding its marker.
Runtime checks reproduced a paused mouse release spending 20 mana and queuing a
teleport; after the fix, mana stayed at 100 and no traversal was queued, while a
fresh cast after resuming still teleported normally. Evidence:
`cache/parity_blink_pause_{before,after,tests}.log`.
Save slots are written to a sibling temporary file, flushed, then renamed over the
destination. A simulated partial-write failure preserves the previous slot; tests
also cover replacement, new slots and stale temporary files. A runtime overwrite/load
cycle restored the newer 60-health snapshot with no temporary files left behind.
Evidence: `cache/parity_atomic_save_{tests,runtime}.log`.
Held movable props now persist by their stable map index. Loading restores the hold,
dynamic body, zero gravity and player collision exclusion without replaying pickup
events. Tests cover delayed body creation and one-shot restoration; a runtime round
trip retained movable 39 in hand and a subsequent throw released it normally.
Evidence: `cache/parity_held_prop_{tests,runtime}.log`.
Loose-prop saves now retain damage, linear/angular momentum, gravity/body mode,
throw attribution state, impact cooldown and release timing. A delayed-body regression
verifies restoration; runtime logging confirmed prop 39 resumed its saved 19.8 m/s
throw (`cache/parity_prop_state_{tests,restore}.log`).

Known outstanding gameplay gaps from source and original-data inspection:

- Loose-prop physics now uses world-time scaling during Rapier's step, with canonical
  velocities retained for saves. Stopped props resist gravity/impulses, held props
  remain movable, and impact/release timers stop with world time. A physics-backed
  test covers stop, resume, half-speed displacement and held-prop exemption; runtime
  saved/loaded throws preserve position, momentum, health and timers under Bend Time
  (`cache/parity_prop_time_{suite,runtime}.log`). Linear/angular damping now scales
  during the step too; physics-backed checks verify reduced drag in half-speed time,
  no momentum loss when stopped, and restored damping settings afterward
  (`cache/parity_prop_damping_suite.log`). Broader original-game comparisons
  of time-dilated collisions and damping remain outstanding.
  Thrown/dropped bodies now use world time too, with their release pose set once
  even when time is stopped. A normal carry/throw runtime check kept NPC 40 at an
  identical position across two stopped-time snapshots, then verified movement after
  Bend Time ended (`cache/parity_body_time_final.log`). Automation's `body` command
  faces the nearest downed NPC for testing the ordinary carry interaction.
  Saves retain thrown bodies' velocity and release-placement state. NPC steering
  excludes these bodies so its floor snapping cannot override flight restoration.
  A frozen NPC 40 retained exact position/flight state across loading, then landed
  after time resumed (`cache/parity_falling_save_final.log`); old saves still load.
  Shoulder carrying now saves the NPC spawner, phase and phase time; loading remaps
  the NPC, rebuilds view parts and suppresses duplicate pickup events. Runtime NPC 40
  returned in Hold and could be thrown (`cache/parity_carry_save_runtime.log`).
  The restored carry screenshot (`cache/shots/parity_carry_restored.png`) shows mesh
  distortion; carried-body rendering still needs investigation and original comparison.
  Follow-up: the slave clip's `anchor_jnt` was ignored. Placement now aligns that
  anchor with the carrier root after animation posing, instead of overlapping the
  two mesh origins. The central intersection is absent in the aligned captures
  (`cache/shots/parity_carry_aligned*.png`), including pitched views and a new lift.
  Drop, re-lift and throw completed; a separate crouched run selected LowSneak and
  released the body (`cache/parity_carry_aligned_crouch.log`). All 63 game tests pass,
  including anchor alignment through camera/visual transforms. Exact shoulder framing
  and transition fidelity still require original-game comparison.
  Carry saves also retain the master clip/cursor. Loading resumes one-shot lift/drop
  animations instead of restarting them; the slave follows the restored master.
  Runtime saved/resumed LowSneak at 0.301s and lift at 0.363s, then reached released
  and Hold states respectively (`cache/parity_carry_transition.log`,
  `cache/parity_carry_lift_transition.log`). All 64 tests pass, including legacy saves
  without the optional cursor and a transition-state serialization round trip.
  Carried slave animations now inherit the master's playback rate and resume posing
  even when the NPC previously had stopped-world time or distance-based pose freezing.
  A regression failed before the fix (cursor mismatch) and now verifies matching
  cursors and completed pose blending; all 65 tests pass. Runtime pickup during
  Bend Time reached Hold, then throwing released NPC 40 with world scale 0
  (`cache/parity_carry_clock_runtime.log`, `cache/parity_carry_clock_tests.log`).
  Thrown bodies sweep their NPC radius horizontally against world/prop cover before
  ground settling. Thin walls cannot be crossed between frame endpoints; impacts
  stop horizontal momentum while gravity continues. Trigger volumes are ignored,
  and bodies already touching cover can move away. All 66 tests pass, including
  thin world/prop cover, removal, sensors and separating motion. Runtime NPC 40 was
  blocked at release and settled without horizontal displacement
  (`cache/parity_body_wall_runtime.log`). This is a body-width flight approximation;
  articulated ragdoll collision parity is still unverified.
  Ground settling now waits for descent, so a nearby floor cannot cancel the upward
  throw impulse. A physics regression verifies ascent and subsequent landing; all
  67 game tests pass. Runtime NPC 40 rose from Y=30.761 to above Y=30.820, hit cover,
  and settled with downward velocity -1.027 m/s (`cache/parity_body_arc_runtime.log`,
  `cache/parity_body_arc_suite.log`).
  NPC restoration now applies saved yaw directly to the transform, including flying
  bodies excluded from ordinary steering. Restored flight selects the same settled
  lying pose as release, without a world-time crossfade that can stall during Bend
  Time. Runtime NPC 40 restored yaw -2.441582 and its corresponding quaternion,
  retained exact frozen position/velocity, then landed after time resumed
  (`cache/parity_body_facing_runtime.log`, `cache/parity_flight_pose_runtime.log`).
  All 68 tests pass, including settled posing with stopped time and a frozen rig.
  Releases now explicitly capture the previous carried pose's hip position before
  selecting the lying animation. The pending release origin is saved, with a legacy
  fallback for older flight snapshots. Runtime stopped-time placement matched the
  sampled hips plus the existing 0.2m offset and survived loading exactly
  (`cache/parity_release_origin_runtime.log`); all 69 tests pass, including pending
  origin serialization and legacy flight-state decoding.
  Animation-cache identity now includes the root-bone index, exact component
  rotation and component offset, alongside case-insensitive bone names. Previously
  17 Streets1 animation bindings were shared by characters with differing root
  translations; after force-recooking L_Streets1_P, none are. The new key prevents
  offset-dependent tracks from being reused across incompatible character meshes.
  Cooker tests (3) and game tests (66) pass; an older carry save restored NPC 40
  and throwing worked on the recooked map (`cache/parity_animation_cache_suite.log`,
  `cache/parity_animation_cache_runtime.log`). Scene version 101 now automatically
  recooks older maps on load to reference the corrected animation bindings. Verified
  this migration in Hound Pits and Daud's base without the recook flag: both reached
  gameplay, wrote version 101 scenes and had zero shared-offset binding conflicts
  (`cache/parity_pub_cache101.log`, `cache/parity_daud_cache101.log`, corresponding
  screenshots in `cache/shots/`). Other maps will migrate on their next load.
  Isolation captures show the distortion disappears with `DH_CARRY_HIDE_VIEW=1`
  (Corvo's hand remains intact) and persists with `DH_CARRY_WORLD_MATERIAL=1`.
  These diagnostic switches narrow the issue to the carried NPC rather than the
  foreground projection alone. Evidence: `cache/shots/parity_carry_arms_only.png`,
  `cache/shots/parity_carry_world_material.png`, and `cache/parity_carry_visual_audit.log`.

- Food now uses each tweak's `m_HealthChange`, rather than a universal 10 health,
  for world/factory pickups and cooked scripted grants. Healthy Appetite adds its
  bonus, capped by maximum health. Runtime checks in `L_Pub_Day_P` confirmed a pear
  healed 10→15 and bluejawed hagfish eggs healed 15→45. Recook maps to include food
  values (verified: `L_Pub_Day_P`); older map caches retain the 10-health fallback.
  Evidence: `cache/parity_food_health_{tests,cook,runtime}.log`.

- Ammunition range audits covered 470 base-game and 434 DLC packages. The base game's
  128 records are fixed; among 471 DLC records, Daud's bolt purse has a 2–3 range.
  Cooking now preserves lower bounds, and world/factory pickups and scripted grants
  roll inclusive quantities. Save restoration retains quantities and weapon identity.
  A runtime round trip retained purse counts 3/2/2/3 in `DLC06_DaudBase_P`.
  Recook maps to include variable ranges (verified: `DLC06_DaudBase_P`). Evidence:
  `cache/ammo_range_audit*/summary.json`, per-package logs, and
  `cache/parity_variable_ammo_runtime_second.log`. The inspection tool now includes
  nonzero static-array indices, which previously hid most ammunition types.

- Bolt recovery now uses `Twk_Projectiles.Twk_Proj_Arrow`'s recovery flags and break
  chance, with the charm's `ArrowBreakingModifier`. Surface, body and mid-air recovery
  passed rewrite runtime checks; representative comparisons against the original remain.
- White rats now use the original white material and swarm probability; Albinos adds
  its chance bonus, and Welcoming Host extends white-rat possession. The runtime log
  confirms a 30-second duration with Welcoming Host. Maps need recooking to include
  the white material (currently recooked: `L_Streets1_P`, `DLC06_DaudBase_P`, `L_Pub_Day_P`); visual and save/load audits
  beyond the current map remain outstanding. Swarm saves now preserve surviving rats,
  their colors, positions, movement state, targets, bite timers and summoned lifetimes.
  A stopped-time runtime round trip retained an identical snapshot of 17 swarms,
  24 rats and four white rats. Active possession now saves its host, remaining time,
  creature body and scripted overrides; host remapping and collider restoration have
  regression coverage. Runtime white-rat, NPC, fish and krust possession persisted
  across loading and ended normally afterward. Krust saves use the host root rather
  than its separate weapon collider.
  A normal aimed level-two cast selected an unaware guard and spent 60 mana.
  Wild-swarm bite intervals, initial delays and minimum/maximum damage now use their
  original tweak values, with regression coverage for slow-frame timing; runtime
  comparison with the original remains outstanding. A bite is a whole number, as the attack
  group's rule has it (`(int)clamp(count x m_fDamagePerBite, m_fMinDamage, m_fMaxDamage)`,
  decoded by roshan's r614/blink research), and on Corvo the swarm doesn't wait its
  `m_fInitialDelayBeforeDealingDamage` (that is for the characters it attacks); before, bites
  carried fractions and Corvo was spared the first second.
  Wild and summoned swarms check walls and movable cover before targeting, biting
  or feeding; a physics-backed regression verifies obstruction and removal of cover.
  Devouring Swarm now reads its level-specific detection, bite interval/damage,
  initial delay, feeding durations and white-rat ratio from the original tweaks.
  Recook game data to populate the new `swarm.1.*` and `swarm.2.*` settings.
- Ammunition capacities and upgrades now apply to world pickups, scripted grants,
  trap salvage and shops. Full ammunition pickups remain available and full shop items
  cannot spend coins. Repeated inventory confiscation preserves previously stashed gear;
  returning it restores capacity upgrades before adding ammunition and respects elixir
  limits. A regression test covers confiscation, save/load, return and duplicate return.
  Broader campaign playthroughs remain outstanding.
  World elixirs also remain available at capacity; health and mana elixirs use their
  separate original limits across pickups, shops and scripted grants.
  Partially collected ammunition bundles retain their unused rounds; saves retain
  remaining amounts for both level-authored and factory-spawned pickups, including
  overlapping factory instances restored over multiple frames.
- Representative original-game visual comparisons and full campaign/UX playthroughs
  remain outstanding. Feature listings above are implementation notes, not parity evidence.

## Workspace layout

| Crate | Purpose |
| --- | --- |
| `crates/upk` | UE3 package reader: LZO/zlib chunks, name/import/export tables, tagged properties, static/skeletal meshes, textures (incl. `.tfc` bulk data) |
| `crates/dhcook` | Cooker: levels and their streaming sublevels, materials and shaders, lightmaps, light volumes, NPC archetypes and factions, Kismet/Matinee, security devices, Wwise audio, Scaleform UI, game data |
| `crates/dhtool` | CLI for cooking and inspecting packages (`cook`, `cook-all`, `cook-ui`, `cook-audio`, `cook-gamedata`, `patch-dialogs`, `patch-post`, `patch-barks`, `patch-objectives`, `patch-music`, `patch-locks`, `patch-gamedata`, `patch-usables`, `patch-pitch`, `patch-matinees`, `patch-ops`, `patch-effects`, `patch-anims`, `patch-npcs`, `animfit`, `propaudit` (every property the packages set, for finding what the cook never reads), `list`, `props`, `findprop`, `swfdump`, `mat`, `graph`, ...) |
| `crates/game` | The Bevy game |

### Cache format (`./cache`)

Everything the game needs is converted ahead of time into formats it can upload directly:

- `maps/<map>.json`: the scene (instances with world transforms, materials, lights, spawners,
  patrol routes, pickups, volumes, fog, NPC types and skeletons, level scripts, security).
- `meshes/*.mesh`: little-endian vertex/index arrays per mesh, in Bevy's coordinate system
  (Y-up, metres).
- `textures/*.tex`: block-compressed mip chains.
- `anims/*.anim`, `audio/`, `ui/`, `game/gamedata.json`, `game/campaign.json` (the campaign
  scripts).

## Automated testing

`DH_SCRIPT` drives the game with scripted input (it never grabs the OS cursor or reads real
input), for example:

```sh
DH_SCRIPT="wait 2; behind lone; attack; wait 1; log; shot kill; exit" ./target/release/dishonored
```

`DH_HIDDEN` draws the game without showing its window (screenshots still work). On a machine
with no display attached Windows never asks a shown window to redraw, and the game would sit on
its first frame.

Commands: `wait S`, `goto X Y Z [S]` (walk there over the level's navmesh, using, swinging at
or jumping onto what holds it up; `DH_GOTO_LOG`), `gototask [N] [S]` (to the N-th objective marker), `hoptask [N|main]` (put down on the walkable floor beside it and use what is there; `main`: the first marker of an objective not optional whose task is not "(Optional)", else of any objective not optional), `under` (what Corvo stands on), `tp/fly X Y Z YAW PITCH`, `look YAW PITCH`, `lookat X Y Z`, `walk S`,
`attack`, `lmbhold S`, `block S`, `key K`, `hold K S`, `rmb`, `rmbhold S`, `mmbhold S`, `behind [N|lone]`,
`front N|NAME [D]` / `behind N|NAME [D]` (D m before or behind a character: beyond 3 m, the
furthest spot with a floor and a clear line to it), `ledge [LOW] [HIGH] [crouch]` (before the nearest edge Corvo could mantle onto, LOW-HIGH m
high; `crouch`, only one he'd arrive crouched on; `DH_MANTLE_LOG` logs what blocks a mantle's
top), `pos` (his position, velocity, footing), `pistol [NAME]` (the nearest hostile character
carries a pistol and turns on him; `bow [NAME]`, a tallboy's bow: `DH_GUN_LOG` logs why it holds), `npchere [D] [NAME]` (the nearest hostile character, or
the nearest whose name holds NAME, moved D m before him), `stream NAME [out]` (a streamed sublevel loads, or goes), `rise D` (Corvo lifted D m and held there), `notarget [0]` (the characters stop seeing Corvo, as `DH_NOTARGET`; `0` they see him again), `hideout` (Corvo crouched in the nearest hideout volume), `keyhole [D]` (before the nearest keyhole, looking at it), `spotlit [D]` (a character stood under the nearest dominant spot light, Corvo looking on), `tpnpc N [NAME]`, `npcidle` (the nearest hostile character stands still facing Corvo), `health N` (set his health: the near-death effects), `hurt D ANGLE` (a blow of D from ANGLE degrees off his view, clockwise: the damage feedback), `aware L1,L2,..` (the awareness markers step through attention levels, 1.5 s each), `location NAME` (the location banner; `_` for spaces), `message TEXT` / `tutorial TEXT` (a HUD game message, a tutorial), `objpopup STATE NAME|TASK[:STATE]|..` (the objectives popup), `breath N` (seconds of breath left: the oxygen gauge), `krust [D] [N]` (hover in front of a river krust), `summon [D] [LEVEL]` (one of Daud's assassins summoned D m ahead, for no enemy), `ring [off]` (the nearest alarm bell rung or silenced), `poses [D]` (the characters within D m left unposed: no animator, frozen, or playing nothing), `possess fish|krust|rat`, `prop [NAME]` (stand at a prop), `weapons`, `explode [D]`, `flare [D]`, `select POWER`, `pickup [health|mana|ammo|rune|charm|N]`, `door`, `use`, `god`, `epp Epp_NAME [0|1]` (a scripted screen effect: Knocked, Weepers), `giveupgrade Twk_Upgrade_NAME`, `kop OP [INPUT]` (activate a level script op: test one step of a sequence), `campos X Y Z YAW PITCH` (hold the view at a point; `campos -` lets go), `givepower NAME LEVEL`, `addobjective NAME` (the objective whose path holds NAME added, as `DisSeqAct_AddObjective`), `taskstate NAME done|failed|active` (the objective or task whose path holds NAME set so), `replay` (the statistics' Replay Mission pressed), `runes N`,
`charms N`, `mana`, `ammo TYPE N` (0 bullets .. 6 grenades, 7 sticky), `fx EFFECT [DIST]`,
`slay [NAME]` (the nearest standing character whose name or pawn holds NAME, `NAME$` whose pawn ends with it, run through by his
blade, wherever it is: a mission's target dealt with, the scripts and statistics told as for any
death), `unplug` (the whale oil tank in the receptacle nearest him taken away), `givekey NAME`
(a key on his ring by the name doors know it by), `usable
[LABEL|#INDEX] [D]` (before a usable object), `noise KIND [RADIUS]`,
`remote EVENT` (a level-script remote event, e.g. `ChangeLvl_fromStreets1_toHub`), `chaos N`,
`ko [NAME]` (a sleep dart into the nearest, or the nearest whose name or pawn holds NAME),
`side [N|lone|NAME]` (3 m off a character's right), `face [NAME]` (aim at the nearest
character), `save N` / `load N`,
`travel MAP`, `log` (position, stats, powers, nearby NPCs), `census`, `floors` (the navmesh's polygons with no floor for Corvo, or no room to stand), `shot NAME`, `exit`. `DH_NOVSYNC=1` disables vsync for benchmarking; a profiling build (`cargo build --release -p dishonored --features profile --target-dir target-prof`,
Bevy's tracing spans) run with `DH_PROFILE=1` logs the costliest systems and schedules every five seconds,
in milliseconds a frame; `cache/sweep.sh` loads
and screenshots every map. `camat NAME [D] [YAW]` holds the view on a character's face (the one speaking, from
Corvo's side; `camat -` lets go). `DH_INTRO=1` keeps the new game's intro in scripted runs;
`DH_MOVIE_SHOT=SECS:PATH` screenshots a movie that far in; `DH_NPC_CLIP_LOG` logs the clips
of the characters near Corvo; `DH_ANIM_CHECK` how each anim set binds to its skeleton. `kuwa` (or
`DH_KUWA=1`) turns on the painterly branch; `DH_AUDIO_LOG` logs the events posted and, each
second, how many sounds play (and the barks said); `DH_BARK_TRACE` the barks asked for and not
said, and why (no line of the voice's for it, held by distance or by the manager, nothing to say
of a distractor); `DH_RTPC_LOG` the sounds whose RTPC curves change them.
`dhtool mapshader <map> [exprs|VF TYPE]` prints a material shader map's uniform expressions
or one of its shaders translated to WGSL (`-` as the vertex factory: its non-mesh shaders);
`dhtool findmap NAME` lists the shader maps of materials by name, `dhtool mattex PKG MAT` the
textures a material's compiled resource samples.
