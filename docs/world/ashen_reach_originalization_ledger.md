# Ashen Reach Originalization Ledger

Review projection of the closed-schema editor data in
`content/ashen-reach/world_originalization.v1.json`, derived from the merged
#1735 world corpus for #1670. The JSON file is the machine-readable source of
truth; this Markdown must be regenerated or rejected when it drifts. The ledger
changes names and original lore only. Level bands, rooms, connections, travel
kinds, reset/repopulation behavior, topology membership, and every other
mechanic remain one-to-one with their source rows.

## Identity contract

- `Stable ID` is opaque, unique, and immutable. Once adopted, an ID is never
  renamed, renumbered, or reused; removal creates a tombstone and additions
  append a new ID.
- `Status` is explicit and closed: `active` rows exactly cover the current
  source inventory; `tombstone` rows retain removed stable/source identities
  outside that inventory and have empty slug, display-name, and lore fields.
- `Canonical slug`, `display name`, and `original lore` are the only
  player-facing columns. They contain original Ashen Reach expression and may
  change only through a reviewed canon migration.
- `Source-history ID` is non-player-facing migration provenance. It contains
  legacy identifiers so importers can perform a deterministic one-time join.
  It must never be rendered, indexed for player search, emitted in shipping
  content, or used as a runtime foreign key after migration.
- Runtime references target `Stable ID`, never a display name or slug. Slugs
  are unique presentation locators, not identity.
- Publication must fail closed on an unmapped source ID, duplicate stable ID,
  normalized slug/name collision, empty lore, legacy source term in a
  player-facing field, or a reference outside the staged ledger. Diagnostics
  must identify record, field, rejected value, and source path. The active
  generation changes only after whole-ledger validation succeeds.

The world/country distinction follows the existing lore bible: **Vhael** is the
realm represented by the world root, while **the Ashen Reach** is the dangerous
Sundering frontier. The other established anchors are preserved verbatim:
**Galdmere**, **Vael Mourn**, **Karthspire**, **the Thornwilds**,
**Hollowgate Deeps**, **the Sunspire**, and **the Verdict Halls**.

## Coverage source of truth

The authored-area inventory is the 114 `AUTHORED_ID` lines emitted by
`issue1704_full_corpus_referential_integrity_holds` from
`area_registry_corpus_tests.rs`; the run also read back 568 connections and 18
used deferred anchors. The remaining identity inventories are read directly
from `known_deferred_area_anchors()` in `area_registry.rs`, the ten `region(...)`
records in `overworld_topology_thera_fixture.rs`, the six `road(...)` records in
`road_network_thera_fixture.rs`, and `THERA_WORLD_ID` in
`overworld_topology_types.rs`.

| Inventory | Source count | Ledger rows |
|---|---:|---:|
| Authored `AreaSpec` corpus | 114 | 114 |
| Known-deferred area anchors | 18 | 18 |
| Topology regions | 10 | 10 |
| Named roads | 6 | 6 |
| World root | 1 | 1 |
| **Total identity records** | **149** | **149** |

Machine generation: `1`. Ledger ID:
`worl_00000000000000000000000000000001`. Length-framed, ordinally sorted
source-inventory SHA-256:
`039f946d2a7bf89ebb4f5d29a8ad1d1a2b1700f38eacd5dd1b35123660c4c473`.

The twelve topology edge IDs, seven nested gate IDs, and two nested crossroad
IDs are relationship/feature records rather than place/road identity records,
so they are not counted in the 149-row identity inventory. Their summaries and
crossroad display text still require the same player-facing forbidden-term
scan when #1670 is implemented. Room, connection, reset, repopulation, tileset,
model, and NPC IDs are likewise outside this world-identity ledger; this
document does not claim coverage of those separate namespaces.

## Authored areas (114/114)

| Source-history ID (non-player-facing) | Stable ID | Canonical slug | Display name | Original lore |
|---|---|---|---|---|
| `area.thera.akan` | `wore_00000000000000000000000000000001` | `ironroot-enclave` | Ironroot Enclave | Forge families keep a stubborn hill refuge where every gate is sealed by witnessed oath. |
| `area.thera.aldevari` | `wore_00000000000000000000000000000002` | `wayfarers-hearth` | Wayfarer's Hearth | A road village feeds travelers, trades rumors, and measures strangers by the names they remember. |
| `area.thera.arial_sky_sanctum` | `wore_00000000000000000000000000000003` | `galecrest-eyrie` | Galecrest Eyrie | Sylphkin wind-halls cling to knife-edged crags above the cloud line. |
| `area.thera.arkham` | `wore_00000000000000000000000000000004` | `brinewatch` | Brinewatch | An eastern harbor keeps watch over storm lanes, drowned ruins, and returning ash-sailed ships. |
| `area.thera.aryth_ocean` | `wore_00000000000000000000000000000005` | `sablewake-ocean` | Sablewake Ocean | Black currents carry distant bells, wreckage, and things that learned no mortal shape. |
| `area.thera.ayr_trinil` | `wore_00000000000000000000000000000006` | `starfall-cloister` | Starfall Cloister | A high cloister records falling lights and the vows made beneath them. |
| `area.thera.azreth_forest` | `wore_00000000000000000000000000000007` | `duskmantle-wood` | Duskmantle Wood | Blue dusk lingers under ancient boughs where paths close behind oathbreakers. |
| `area.thera.balator` | `wore_00000000000000000000000000000008` | `amberfield` | Amberfield | Grain roads and militia bells bind a prosperous field-town to the capital. |
| `area.thera.barovia` | `wore_00000000000000000000000000000009` | `greyfen-borough` | Greyfen Borough | Slate roofs rise from fog meadows whose old boundary stones remember vanished houses. |
| `area.thera.basilica` | `wore_0000000000000000000000000000000a` | `house-of-mended-light` | House of Mended Light | Pilgrims seek healing beneath windows repaired with gold-veined glass. |
| `area.thera.blackclaw` | `wore_0000000000000000000000000000000b` | `rookclaw` | Rookclaw | A hard northern settlement prizes scouts who can read snow, smoke, and carrion birds. |
| `area.thera.blackwater` | `wore_0000000000000000000000000000000c` | `murkglass-mere` | Murkglass Mere | Still dark water reflects false stars and swallows careless torchlight. |
| `area.thera.castle_of_akan` | `wore_0000000000000000000000000000000d` | `ironroot-bastion` | Ironroot Bastion | The enclave's upper fortress guards furnaces, clan archives, and a sealed under-road. |
| `area.thera.coral_head` | `wore_0000000000000000000000000000000e` | `emberreef-crown` | Emberreef Crown | Red reefs break the sea into narrow channels prized by pilots and raiders. |
| `area.thera.coral_palace` | `wore_0000000000000000000000000000000f` | `tideglass-court` | Tideglass Court | A flooded court of translucent stone holds treaties written for both shore and sea. |
| `area.thera.cragstone` | `wore_00000000000000000000000000000010` | `flintwatch` | Flintwatch | A mountain town controls the safest ascent into the fortress country. |
| `area.thera.crystal_island` | `wore_00000000000000000000000000000011` | `prism-isle` | Prism Isle | Sunlight fractures across singing cliffs and reveals doors only at dawn. |
| `area.thera.dagdan` | `wore_00000000000000000000000000000012` | `bellowsend` | Bellowsend | Smiths, caravan guards, and discharged soldiers crowd a soot-bright guild town. |
| `area.thera.darsylon` | `wore_00000000000000000000000000000013` | `briarhold` | Briarhold | Wood-elf namekeepers defend a living settlement folded between thorn and stone. |
| `area.thera.desert_of_araile` | `wore_00000000000000000000000000000014` | `shiverglass-desert` | Shiverglass Desert | Heat-fused plains ring like glass while cold winds cut them after sunset. |
| `area.thera.dra_melkhur` | `wore_00000000000000000000000000000015` | `cindervault` | Cindervault | A buried redoubt stores forbidden engines behind doors warm to the touch. |
| `area.thera.dragon_sea` | `wore_00000000000000000000000000000016` | `wyrmwake-sea` | Wyrmwake Sea | Ashen Dragon shadows and volcanic shoals make every eastern crossing a wager. |
| `area.thera.dranettie_wood` | `wore_00000000000000000000000000000017` | `elderhush-wood` | Elderhush Wood | Trees older than the roads shelter quiet courts and grudges measured in generations. |
| `area.thera.drogran_hills` | `wore_00000000000000000000000000000018` | `cairnback-hills` | Cairnback Hills | Long ridges carry watch cairns, shepherd trails, and graves without markers. |
| `area.thera.eil_shaeria` | `wore_00000000000000000000000000000019` | `moonfall-ossuary` | Moonfall Ossuary | Pale vaults preserve bones whose names were scraped away during the Sundering. |
| `area.thera.elemental_temple` | `wore_0000000000000000000000000000001a` | `shrine-of-four-breaths` | Shrine of Four Breaths | Rival keepers bind flame, flood, stone, and gale into one precarious sanctuary. |
| `area.thera.emerald_forest` | `wore_0000000000000000000000000000001b` | `greenveil-forest` | Greenveil Forest | Dense green shadow conceals root shrines and trails grown for invited feet alone. |
| `area.thera.evermoon_hollow` | `wore_0000000000000000000000000000001c` | `nightbell-hollow` | Nightbell Hollow | A secluded village rings silver bells whenever moonlight vanishes from its basin. |
| `area.thera.feanwyyn_weald` | `wore_0000000000000000000000000000001d` | `lanternleaf-weald` | Lanternleaf Weald | Luminous leaves mark safe camps until the forest decides a traveler has overstayed. |
| `area.thera.fields_of_balatorn` | `wore_0000000000000000000000000000001e` | `amberfield-downs` | Amberfield Downs | Broad farms feed the central roads and hide old war trenches beneath the wheat. |
| `area.thera.forest_of_nowhere` | `wore_0000000000000000000000000000001f` | `lostbough` | Lostbough | Distances fold under blank-canopied trees, returning wanderers to choices they avoided. |
| `area.thera.forest_of_prosimy` | `wore_00000000000000000000000000000020` | `whisperroot-forest` | Whisperroot Forest | Root hollows repeat overheard names and lure seekers toward unfinished oaths. |
| `area.thera.forgotten_crypts` | `wore_00000000000000000000000000000021` | `nameless-reliquaries` | Nameless Reliquaries | Broken burial vaults hold relics severed from every surviving family record. |
| `area.thera.frigid_wasteland` | `wore_00000000000000000000000000000022` | `white-ash-waste` | White Ash Waste | Wind drives pale grit over frozen ground where fire leaves no warmth. |
| `area.thera.galadon` | `wore_00000000000000000000000000000023` | `galdmere` | Galdmere | The free crossroads capital shelters the Mourning Wall, guild halls, and uneasy faction peace. |
| `area.thera.galadon.copeham_inn` | `wore_00000000000000000000000000000024` | `hearth-at-the-crossroads` | Hearth at the Crossroads | A crowded inn trades beds, job notices, and reliable directions beyond Galdmere's gates. |
| `area.thera.galadon.goblin_village` | `wore_00000000000000000000000000000025` | `tattercap-warren` | Tattercap Warren | Resourceful tunnel clans salvage the city's castoffs into homes, traps, and trade goods. |
| `area.thera.galadon.graveyard` | `wore_00000000000000000000000000000026` | `mourning-fields` | Mourning Fields | Galdmere's dead lie beneath name-stones tended by families and public mourners. |
| `area.thera.galadon.kobold_warrens` | `wore_00000000000000000000000000000027` | `scaledigger-warrens` | Scaledigger Warrens | Small scaled miners honeycomb the eastern clay banks with ingenious defenses. |
| `area.thera.galadon.lumber_yard` | `wore_00000000000000000000000000000028` | `eastgate-timberyard` | Eastgate Timberyard | Rafts, saw pits, and guarded stockpiles supply the capital's ceaseless repairs. |
| `area.thera.goblin_outpost` | `wore_00000000000000000000000000000029` | `tattercap-watch` | Tattercap Watch | A rough frontier post warns the warrens of patrols, monsters, and profitable wreckage. |
| `area.thera.grinning_skull_village` | `wore_0000000000000000000000000000002a` | `redtusk-camp` | Redtusk Camp | Orc warbands settle feuds around a scarred council ring before marching toward the Reach. |
| `area.thera.halfling_lands` | `wore_0000000000000000000000000000002b` | `barleyhome-shires` | Barleyhome Shires | Low hills, deep pantries, and fiercely defended footpaths sustain close-knit river families. |
| `area.thera.hamsah_mu_tazz` | `wore_0000000000000000000000000000002c` | `saffron-gate` | Saffron Gate | A southern caravan city controls wells, spice markets, and passage into the glass deserts. |
| `area.thera.high_lords_keep` | `wore_0000000000000000000000000000002d` | `verdict-halls` | The Verdict Halls | Fortified courts of the Iron Verdict bind warrants, prisons, and public judgment behind one causeway. |
| `area.thera.hillcrest` | `wore_0000000000000000000000000000002e` | `highmere` | Highmere | A cold upland guild town overlooks the northern roads and trains disciplined sentries. |
| `area.thera.imperial_lands_sewers` | `wore_0000000000000000000000000000002f` | `crownfall-sewers` | Crownfall Sewers | Buried drains connect abandoned estates to contraband routes and deeper breaches. |
| `area.thera.inn_of_the_eternal_star` | `wore_00000000000000000000000000000030` | `waystar-inn` | Waystar Inn | A lantern-topped inn marks the northern junction and keeps a ledger of missing travelers. |
| `area.thera.isle_of_corte` | `wore_00000000000000000000000000000031` | `saltwind-isle` | Saltwind Isle | Cliff villages harvest storm salt and signal ships through dangerous outer lanes. |
| `area.thera.jade_mountains` | `wore_00000000000000000000000000000032` | `verdigris-peaks` | Verdigris Peaks | Green-streaked mountains conceal copper shrines and perilous high passes. |
| `area.thera.keep_of_ceawlin` | `wore_00000000000000000000000000000033` | `stormward-keep` | Stormward Keep | Weather-beaten walls command a strategic ridge where rival banners never stay lowered. |
| `area.thera.keep_of_fhalaugash` | `wore_00000000000000000000000000000034` | `ashbarrow-citadel` | Ashbarrow Citadel | A fortress raised over royal tombs turns every siege into a quarrel with the dead. |
| `area.thera.keep_of_the_righteous` | `wore_00000000000000000000000000000035` | `sunspire` | The Sunspire | The Dawnward's white citadel holds lamp-lit trials and the strongest wards against Hollow fog. |
| `area.thera.kuo_toa_lair` | `wore_00000000000000000000000000000036` | `brineborn-grotto` | Brineborn Grotto | Amphibious clans keep tide altars in caves reachable only through submerged passages. |
| `area.thera.loch_grynmear` | `wore_00000000000000000000000000000037` | `mirrorfen-loch` | Mirrorfen Loch | A long dark lake mirrors weather that has not yet arrived. |
| `area.thera.loch_terradian` | `wore_00000000000000000000000000000038` | `thunderbowl-lake` | Thunderbowl Lake | Mountain thunder circles this deep basin while old stone steps descend below its shore. |
| `area.thera.lord_tabershaw_keep` | `wore_00000000000000000000000000000039` | `oathbreak-keep` | Oathbreak Keep | A disgraced border fortress is divided among heirs, deserters, and unpaid ghosts of duty. |
| `area.thera.mal_trakis` | `wore_0000000000000000000000000000003a` | `embermaw-caldera` | Embermaw Caldera | A volcanic stronghold surrounds vents believed to breathe with the wounded Weave. |
| `area.thera.mansion_of_vdramir` | `wore_0000000000000000000000000000003b` | `house-of-still-curtains` | House of Still Curtains | An isolated manor preserves a vanished household's routines long after its windows went dark. |
| `area.thera.marsh_belt` | `wore_0000000000000000000000000000003c` | `reedbound-march` | Reedbound March | Reed islands, hidden causeways, and toll skiffs form a shifting western border. |
| `area.thera.mausoleum` | `wore_0000000000000000000000000000003d` | `house-of-last-names` | House of Last Names | A sealed memorial house guards pedigrees too dangerous for the public wall. |
| `area.thera.mines_of_zakiim` | `wore_0000000000000000000000000000003e` | `candledeep-mines` | Candledeep Mines | Narrow workings follow a luminous seam toward caverns no miner will claim. |
| `area.thera.mortorn` | `wore_0000000000000000000000000000003f` | `karthspire` | Karthspire | The Onyx Dominion rules from a black fortress-mountain rooted in dwarf forges and sealed deeps. |
| `area.thera.moudrilar_monastery` | `wore_00000000000000000000000000000040` | `silent-bell-monastery` | Silent Bell Monastery | Cloistered mourners ring one soundless bell for every name surrendered to secrecy. |
| `area.thera.mount_calandaryl` | `wore_00000000000000000000000000000041` | `mount-dawnscar` | Mount Dawnscar | Sunrise strikes a bright mineral wound across this treacherous summit. |
| `area.thera.mount_kiadana_rah` | `wore_00000000000000000000000000000042` | `mount-cinderwake` | Mount Cinderwake | Ashen Dragons nest above lava tubes where Sundering relics surface. |
| `area.thera.nanthor` | `wore_00000000000000000000000000000043` | `windscar-expanse` | Windscar Expanse | Relentless crosswinds expose travelers and erase tracks from the open country. |
| `area.thera.northern_foothills` | `wore_00000000000000000000000000000044` | `frostroot-foothills` | Frostroot Foothills | Pine valleys and stone roots funnel northern travel toward a few guarded climbs. |
| `area.thera.northern_mountains` | `wore_00000000000000000000000000000045` | `crownfrost-range` | Crownfrost Range | Icebound peaks divide the northern settlements from the high lairs beyond. |
| `area.thera.octagonal_tower` | `wore_00000000000000000000000000000046` | `eightfold-watch` | Eightfold Watch | Eight chambers turn around a fixed central stair as the constellations change. |
| `area.thera.open_plains` | `wore_00000000000000000000000000000047` | `longwind-prairie` | Longwind Prairie | Grassland roads expose caravans for miles beneath a vast and unforgiving sky. |
| `area.thera.oryx_steppes` | `wore_00000000000000000000000000000048` | `hornrunner-steppe` | Hornrunner Steppe | Migrating herds and mounted families contest the sparse wells of the southern grasslands. |
| `area.thera.past.citadel_of_ostalagiah` | `wore_00000000000000000000000000000049` | `first-crown-citadel` | First-Crown Citadel | In the remembered age, an unbroken royal fortress still believes its law is eternal. |
| `area.thera.past.delar_tol` | `wore_0000000000000000000000000000004a` | `shardcourt-beforefall` | Shardcourt Beforefall | The bright court stands whole here, moments before pride turns its towers into ruins. |
| `area.thera.past.maethien` | `wore_0000000000000000000000000000004b` | `mournhold-beforefall` | Mournhold Beforefall | A living city prepares a festival whose names the present remembers only from graves. |
| `area.thera.past.past_grove` | `wore_0000000000000000000000000000004c` | `first-breath-grove` | First-Breath Grove | The time-touched wood preserves a morning from before mortal graves existed. |
| `area.thera.past.plains_of_arendyl` | `wore_0000000000000000000000000000004d` | `sunlit-namefields` | Sunlit Namefields | Banners cross fertile plains before the wars that stripped their houses from memory. |
| `area.thera.past.the_battlefield` | `wore_0000000000000000000000000000004e` | `field-of-unbroken-oaths` | Field of Unbroken Oaths | Armies repeat the instant before battle while travelers decide which vow to disturb. |
| `area.thera.past.wagon_marked_road` | `wore_0000000000000000000000000000004f` | `remembered-road` | The Remembered Road | Fresh wagon ruts lead through an age that has not yet learned what it will lose. |
| `area.thera.pyramid_of_azhan` | `wore_00000000000000000000000000000050` | `ashglass-pyramid` | Ashglass Pyramid | A black-glass tomb focuses desert light onto chambers sealed since the Sundering. |
| `area.thera.river_fords_of_the_spine` | `wore_00000000000000000000000000000051` | `spinewater-fords` | Spinewater Fords | Seasonal crossings bind the central roads until floodwater rearranges every safe path. |
| `area.thera.ruined_keep` | `wore_00000000000000000000000000000052` | `crownbreak-ruin` | Crownbreak Ruin | Collapsed walls shelter scavengers around a throne split cleanly in two. |
| `area.thera.ruins_of_delar_tol` | `wore_00000000000000000000000000000053` | `shardcourt-ruins` | Shardcourt Ruins | Jagged towers preserve mirrored fragments of a court erased by its own magic. |
| `area.thera.ruins_of_maethien` | `wore_00000000000000000000000000000054` | `mournhold-ruins` | Mournhold Ruins | Empty streets answer to names spoken in the distant Beforefall city. |
| `area.thera.sands_of_sorrow` | `wore_00000000000000000000000000000055` | `weeping-dunes` | Weeping Dunes | Wind draws low voices from buried stone, leading mourners away from the road. |
| `area.thera.sea_of_despair` | `wore_00000000000000000000000000000056` | `griefwater-sea` | Griefwater Sea | Grey swells and sudden calms surround ships with echoes of their lost crews. |
| `area.thera.seantryn_modan` | `wore_00000000000000000000000000000057` | `vael-mourn` | Vael Mourn | The drowned coastal city keeps Vesper Court bell rites and salt-stained archives of lost names. |
| `area.thera.seantryn_wetlands` | `wore_00000000000000000000000000000058` | `bellwater-fens` | Bellwater Fens | Brackish channels carry the drowned city's bells farther than any road. |
| `area.thera.spiderhaunt_woods` | `wore_00000000000000000000000000000059` | `silken-gloom` | Silken Gloom | Pale webs bind a dead forest into bridges, nests, and deceptive clearings. |
| `area.thera.tahril_mountains` | `wore_0000000000000000000000000000005a` | `scorchspine-range` | Scorchspine Range | Sun-blasted ridges guard the southern route and conceal fire-scarred caves. |
| `area.thera.teth_azeleth` | `wore_0000000000000000000000000000005b` | `brasswind-market` | Brasswind Market | Nomad houses and desert traders assemble a city of awnings around protected wells. |
| `area.thera.the_pass` | `wore_0000000000000000000000000000005c` | `cinder-notch` | Cinder Notch | A narrow mountain cut turns wind, ambush, and rockfall into equal threats. |
| `area.thera.tir_talath` | `wore_0000000000000000000000000000005d` | `skywall` | Skywall | A steep citadel-town controls the northwest interior from terraces cut into pale rock. |
| `area.thera.tower_of_dragons` | `wore_0000000000000000000000000000005e` | `wyrmwatch-tower` | Wyrmwatch Tower | Hunters study ash plumes and wing shadows from a tower repeatedly scorched but never abandoned. |
| `area.thera.tower_of_high_sorcery` | `wore_0000000000000000000000000000005f` | `weaveglass-tower` | Weaveglass Tower | Mage circles test Invocation inside transparent chambers that reveal every failed restraint. |
| `area.thera.tower_of_trothon` | `wore_00000000000000000000000000000060` | `stormscribe-tower` | Stormscribe Tower | Copper instruments write lightning into a dangerous archive of weather and prophecy. |
| `area.thera.udgaard` | `wore_00000000000000000000000000000061` | `frostmere` | Frostmere | A northern walled city survives through strict winter law, stockpiles, and road patrols. |
| `area.thera.udgaardian_plains` | `wore_00000000000000000000000000000062` | `frostmere-plains` | Frostmere Plains | Cold grasslands expose raiders and travelers between the city and the foothills. |
| `area.thera.underdark.arin_gird` | `wore_00000000000000000000000000000063` | `onyx-rootvault` | Onyx Rootvault | Deep-dwarf vaults brace Karthspire's roots with iron law and older resentment. |
| `area.thera.underdark.gol_galath` | `wore_00000000000000000000000000000064` | `deepforge-dominion` | Deepforge Dominion | A subterranean forge-state claims every vein, tunnel, and life beneath its anvils. |
| `area.thera.underdark.mines` | `wore_00000000000000000000000000000065` | `hollowiron-mines` | Hollowiron Mines | Abandoned workings expose metal that remembers voices and bends toward the dark. |
| `area.thera.underdark.svirfneblin_enclave` | `wore_00000000000000000000000000000066` | `candlefolk-enclave` | Candlefolk Enclave | Deep-Kin stonekeepers hide a disciplined refuge behind lightless wards and false walls. |
| `area.thera.underdark.troglodyte_caverns` | `wore_00000000000000000000000000000067` | `stonejaw-caverns` | Stonejaw Caverns | Feral tunnel clans hunt through sulfur caves split by underground rivers. |
| `area.thera.underdark.tunnels` | `wore_00000000000000000000000000000068` | `hollowgate-deeps` | Hollowgate Deeps | Cavern shrines descend toward the thinnest barrier between the Weave and the Hollow. |
| `area.thera.underdark.velkyn_oloth` | `wore_00000000000000000000000000000069` | `gloamweb-hold` | Gloamweb Hold | Ashkin houses wage quiet wars across bridges suspended over a starless chasm. |
| `area.thera.vale_of_arendyl` | `wore_0000000000000000000000000000006a` | `vale-of-first-light` | Vale of First Light | A tranquil valley hides the time breach leading into Vhael's remembered past. |
| `area.thera.violet_woodland` | `wore_0000000000000000000000000000006b` | `amaranth-copse` | Amaranth Copse | Purple leaves stain moonlit pools used for secret rites and dangerous medicines. |
| `area.thera.voralian` | `wore_0000000000000000000000000000006c` | `rivercrown` | Rivercrown | A disciplined river city guards eastern trade with bridges, patrols, and old civic pride. |
| `area.thera.wastes_of_nonviel` | `wore_0000000000000000000000000000006d` | `saltblight-waste` | Saltblight Waste | White salt pans conceal sinkholes, mirages, and camps built around poisoned wells. |
| `area.thera.waters_of_the_deep` | `wore_0000000000000000000000000000006e` | `deepwake-waters` | Deepwake Waters | Ocean trenches disturb the surface with warm currents and unfamiliar songs. |
| `area.thera.whistlewood` | `wore_0000000000000000000000000000006f` | `singing-timber` | Singing Timber | Hollow trunks turn every wind into signals understood by local guides. |
| `area.thera.xvart_lair` | `wore_00000000000000000000000000000070` | `ashrat-den` | Ashrat Den | Smoke-stained scavengers defend a maze of burrows beneath the southern steppe. |
| `area.thera.ysigrath` | `wore_00000000000000000000000000000071` | `mirecrown` | Mirecrown | A Saur homeland rises on timber mounds above sacred, predator-filled marshes. |
| `area.thera.ysigrath_swamp` | `wore_00000000000000000000000000000072` | `mirecrown-bog` | Mirecrown Bog | Brackish channels protect scale-folk shrines and swallow armored trespassers. |

## Known-deferred area anchors (18/18)

These rows reserve stable identity now. Their future `AreaSpec` must adopt the
reserved ID rather than minting a new one.

| Source-history ID (non-player-facing) | Stable ID | Canonical slug | Display name | Original lore |
|---|---|---|---|---|
| `area.thera.aturi` | `wore_00000000000000000000000000000073` | `ashfall-reach` | Ashfall Reach | Thin-Weave storms expose ruins along the frontier's unstable eastern shelf. |
| `area.thera.eastern_road` | `wore_00000000000000000000000000000074` | `old-ash-road-corridor` | Old Ash Road Corridor | Galdmere's eastern road frays into black dust as it approaches the Sundering scar. |
| `area.thera.eaststride_reach` | `wore_00000000000000000000000000000075` | `lampward-reach` | Lampward Reach | Dawnward shelters mark a contested approach through ash fog and broken ravines. |
| `area.thera.northwest_reaches` | `wore_00000000000000000000000000000076` | `karthward-uplands` | Karthward Uplands | High roads, ruined forts, and Dominion patrols converge beneath Karthspire. |
| `area.thera.southern_reaches` | `wore_00000000000000000000000000000077` | `saffron-marches` | Saffron Marches | Caravan wells and wind-scoured watchposts carry southern trade toward the wound. |
| `area.thera.the_wastes` | `wore_00000000000000000000000000000078` | `ashen-reach` | The Ashen Reach | The grey half-real frontier over the Sundering scar yields relics, monsters, and dangerous magic. |
| `area.thera.western_reaches` | `wore_00000000000000000000000000000079` | `westmere-reach` | Westmere Reach | Moor roads and living hedges form the uneasy boundary between city law and root law. |
| `area.thera.arkham.outlying_villages` | `wore_0000000000000000000000000000007a` | `brinewatch-outparishes` | Brinewatch Outparishes | Fishing and farm hamlets ring the harbor, sharing storm bells and militia levies. |
| `area.thera.arkham.ranger_woods` | `wore_0000000000000000000000000000007b` | `lanternwarden-wood` | Lanternwarden Wood | Coastal scouts maintain hidden beacons under wind-bent pines. |
| `area.thera.arkham.the_dragon_port` | `wore_0000000000000000000000000000007c` | `ashwing-harbor` | Ashwing Harbor | A fortified outer port watches the sea for raiders and Ashen Dragon flights. |
| `area.thera.arkham.village_of_azuremain` | `wore_0000000000000000000000000000007d` | `bluewake-village` | Bluewake Village | Dyed sails and tide gardens distinguish a sheltered village beyond the harbor walls. |
| `area.thera.darsylon.elven_sentry_woods` | `wore_0000000000000000000000000000007e` | `thornward-sentinels` | Thornward Sentinels | Wood-elf wardens shape a defensive forest that observes every western road. |
| `area.thera.seantryn_modan.caravans_of_the_jhaana` | `wore_0000000000000000000000000000007f` | `bellroad-caravans` | Bellroad Caravans | Traveling archive wagons exchange salt, stories, and verified names between distant settlements. |
| `area.thera.seantryn_modan.felar_encampment` | `wore_00000000000000000000000000000080` | `felisar-reedcamp` | Felisar Reedcamp | Felisar scouts maintain a seasonal wetland camp above the flood line. |
| `area.thera.seantryn_modan.qhabiszan` | `wore_00000000000000000000000000000081` | `siltmarket` | Siltmarket | A floating market follows Vael Mourn's tides and trades salvage from drowned streets. |
| `area.thera.tir_talath.ranger_woods_south` | `wore_00000000000000000000000000000082` | `southwatch-wood` | Southwatch Wood | Mountain rangers guard hidden approaches below Skywall's terraces. |
| `area.thera.udgaard.bjornstead_farm` | `wore_00000000000000000000000000000083` | `rimebarley-farm` | Rimebarley Farm | A fortified winter farm proves hardy grain can survive beyond Frostmere's walls. |
| `area.thera.voralian.bramblefield` | `wore_00000000000000000000000000000084` | `briarbank` | Briarbank | Thorny river meadows hide smugglers, herbalists, and the remains of an older bridge. |

## Topology regions (10/10)

| Source-history ID (non-player-facing) | Stable ID | Canonical slug | Display name | Original lore |
|---|---|---|---|---|
| `region.thera.central_crossroads` | `wore_00000000000000000000000000000085` | `galdmere-heartlands` | Galdmere Heartlands | Roads, farms, guild towns, and memorial customs orbit the free capital. |
| `region.thera.northern_reach` | `wore_00000000000000000000000000000086` | `frostward-reach` | Frostward Reach | Winter cities and exposed plains climb toward a crown of frozen mountains. |
| `region.thera.eastern_arkham` | `wore_00000000000000000000000000000087` | `brinewatch-coast` | Brinewatch Coast | Storm harbors, old tombs, and watchtowers guard the eastern sea lanes. |
| `region.thera.southern_desert` | `wore_00000000000000000000000000000088` | `sunscorch-expanse` | Sunscorch Expanse | Glass deserts, high steppe, and caravan cities compete for water and passage. |
| `region.thera.western_seantryn` | `wore_00000000000000000000000000000089` | `vael-mourn-wetlands` | Vael Mourn Wetlands | Bell-haunted fens and reed roads surround the drowned city of memory. |
| `region.thera.darsylon_wilds` | `wore_0000000000000000000000000000008a` | `thornwilds` | The Thornwilds | Old forest and moor enforce root law against roads, walls, and careless fire. |
| `region.thera.northwest_keeps` | `wore_0000000000000000000000000000008b` | `karthward-holds` | Karthward Holds | Mountain towns, rival keeps, and broken towers contest the approaches to Karthspire. |
| `region.thera.the_underdark` | `wore_0000000000000000000000000000008c` | `hollowgate-underrealm` | Hollowgate Underrealm | Mines, deep holds, and cavern shrines spread beneath Vhael around the Hollow's nearest leaks. |
| `region.thera.the_past` | `wore_0000000000000000000000000000008d` | `beforefall-vhael` | Beforefall Vhael | A time breach preserves roads and kingdoms from before the Sundering. |
| `region.thera.island_seas` | `wore_0000000000000000000000000000008e` | `sablewake-isles` | Sablewake Isles | Reef courts, storm islands, and deepwater routes lie beyond the continental coasts. |

## Named roads (6/6)

| Source-history ID (non-player-facing) | Stable ID | Canonical slug | Display name | Original lore |
|---|---|---|---|---|
| `road.thera.north_road` | `wore_0000000000000000000000000000008f` | `mourning-road` | Mourning Road | The capital's northern artery links roadside memorials, the Waystar Inn, and Frostmere. |
| `road.thera.eastern_road` | `wore_00000000000000000000000000000090` | `old-ash-road` | Old Ash Road | The road leaves Galdmere's East Gate and grows less certain toward Brinewatch and the Reach. |
| `road.thera.holy_road` | `wore_00000000000000000000000000000091` | `lamp-road` | Lamp Road | Dawnward lantern stones guide pilgrims toward the Vale of First Light during Hollow fog. |
| `road.thera.southern_desert_road` | `wore_00000000000000000000000000000092` | `saffron-road` | Saffron Road | Guarded wells carry caravans from Galdmere through Saffron Gate into the southern deserts. |
| `road.thera.silverpine_road` | `wore_00000000000000000000000000000093` | `bellwater-road` | Bellwater Road | Rivercrown's eastern road ends among dark water, reed ferries, and bell-carrying mist. |
| `road.thera.tir_talath_pass` | `wore_00000000000000000000000000000094` | `karth-pass` | Karth Pass | A guarded mountain choke links the northern uplands to the fortress country. |

## World root (1/1)

| Source-history ID (non-player-facing) | Stable ID | Canonical slug | Display name | Original lore |
|---|---|---|---|---|
| `world.thera` | `wore_00000000000000000000000000000095` | `vhael` | Vhael | A war-scarred realm where the Weave remembers the dead, the Hollow presses at the Sundering wound, and a name can outlive a body. |

## Adoption gate

This proposal becomes an authoritative shipping ledger only when the
implementation independently reconstructs all five source inventories and
proves exact set equality against these 149 source-history IDs. Counts alone
are insufficient. The gate must also scan every canonical slug, display name,
and lore value against the forbidden source-term registry; verify all graph,
topology, road, gate, and crossroad references resolve through stable IDs; stage
and read back the physical stored generation; then switch the active manifest
last. Any mismatch leaves the previous active generation byte-for-byte intact.
Removed identities remain as empty tombstone rows but are excluded from the
active-inventory fingerprint and exact-coverage comparison.
