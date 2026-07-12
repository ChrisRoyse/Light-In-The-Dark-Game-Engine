// #1657 crypts & undead sites (parent #1598, world-graph nodes #1632, framework #987).
// Level bands and denizen rosters are factual from the CF area registry
// (https://wiki.carrionfields.net/game/areas) and the #1657 issue body; only
// name/lore is originalized per #984. Each is a Dungeon: entrance -> descending
// corridors -> inner chambers -> boss vault, with a locked reliquary and a hidden
// secret passage (#944). Undead here ignore visual stealth but hear (sound-only
// perception, #1600) amid crypt-echo acoustics (#1628).

use crate::rpg::{
    AreaSpec, ConnectionDirection, ConnectionDiscovery, GALADON_AREA_ID, RoomConcealment, RoomKind,
    TravelKind,
};

use super::rpg_dungeons_thera_support::{
    ARKHAM_AREA_ID, DungeonSpecInput, EASTSTRIDE_REACH_AREA_ID, EIL_SHAERIA_AREA_ID,
    FORGOTTEN_CRYPTS_AREA_ID, GRAVEYARD_AREA_ID, MAUSOLEUM_AREA_ID, NORTHWEST_REACHES_AREA_ID,
    RUINS_OF_MAETHIEN_AREA_ID, VORALIAN_CORRIDOR_AREA_ID, dungeon_spec, external, hidden_internal,
    internal, locked_internal, room,
};

// #1657 Graveyard (3-10 CF; the shared newbie undead ground next to Galadon, #1636).
// area_id reuses GRAVEYARD_AREA_ID so Galadon's `conn.galadon.to_graveyard` resolves.
pub(crate) fn graveyard_area_spec() -> AreaSpec {
    let a = GRAVEYARD_AREA_ID;
    dungeon_spec(DungeonSpecInput {
        area_id: a,
        display_name: "Graveyard",
        source_issue: 1657,
        extra_canon: &[1600, 1628, 1636],
        level: (1, 10),
        summary: "The consecrated ground just off Galadon's Holy Road: a walled graveyard whose \
            sunken tombs descend into crypts. Skeletons, graverobbers, zombies, ghouls, and a \
            banshee haunt it for the righteous; mourners, gravediggers, and ghosts for the wicked.",
        slug: "graveyard",
        silhouette: "walled hillside graveyard of leaning headstones over a descending crypt warren",
        extra_props: &["prop.crypt.headstone", "prop.crypt.iron_grave_gate"],
        notes: &[
            "Level band 1-10 and denizen roster are factual (CF area registry + #1657); \
                originalized name/lore only (#984).",
            "Undead ignore visual stealth but hear intruders (sound-only perception, #1600); \
                crypt-echo acoustics per #1628.",
        ],
        rooms: vec![
            room("room.graveyard.gate", "Iron Grave Gate", RoomKind::Gate,
                "The rusted gate off the Holy Road where gravediggers keep their vigil.",
                RoomConcealment::GateChokepoint, &["npc.graveyard.gravedigger"]),
            room("room.graveyard.grounds", "Graveyard Grounds", RoomKind::Chamber,
                "Leaning headstones and disturbed earth; skeletons and graverobbers wander.",
                RoomConcealment::None, &["npc.graveyard.skeleton", "npc.graveyard.graverobber"]),
            room("room.graveyard.crypt_stair", "Crypt Stair", RoomKind::Chamber,
                "A stair spiralling down into the sunken tombs; echoes carry every footfall.",
                RoomConcealment::None, &[]),
            room("room.graveyard.tombs", "Sunken Tombs", RoomKind::Chamber,
                "Flooded burial vaults where zombies and ghouls shamble in the dark.",
                RoomConcealment::HiddenLayer, &["npc.graveyard.zombie", "npc.graveyard.ghoul"]),
            room("room.graveyard.banshee_vault", "Banshee's Vault", RoomKind::Chamber,
                "The deepest tomb, where a wailing banshee guards the oldest dead.",
                RoomConcealment::None, &["npc.graveyard.banshee"]),
            room("room.graveyard.reliquary", "Hidden Reliquary", RoomKind::Landmark,
                "A sealed reliquary of grave-goods behind a mourner-warded door.",
                RoomConcealment::HiddenLayer, &[]),
        ],
        connections: vec![
            external("conn.graveyard.to_galadon", "room.graveyard.gate", GALADON_AREA_ID,
                ConnectionDirection::East, TravelKind::Path, ConnectionDiscovery::Visible),
            internal("conn.graveyard.enter", a, "room.graveyard.gate", "room.graveyard.grounds",
                ConnectionDirection::In, TravelKind::Path),
            internal("conn.graveyard.descend", a, "room.graveyard.grounds",
                "room.graveyard.crypt_stair", ConnectionDirection::Down, TravelKind::Descend),
            internal("conn.graveyard.stair", a, "room.graveyard.crypt_stair", "room.graveyard.tombs",
                ConnectionDirection::Down, TravelKind::Stair),
            internal("conn.graveyard.to_boss", a, "room.graveyard.tombs",
                "room.graveyard.banshee_vault", ConnectionDirection::In, TravelKind::Path),
            locked_internal("conn.graveyard.reliquary_door", a, "room.graveyard.banshee_vault",
                "room.graveyard.reliquary", ConnectionDirection::In, TravelKind::Stair,
                "lock.graveyard.reliquary"),
            hidden_internal("conn.graveyard.secret", a, "room.graveyard.crypt_stair",
                "room.graveyard.reliquary", ConnectionDirection::Down, TravelKind::Descend,
                ConnectionDiscovery::Hidden),
        ],
    })
}

// #1657 Mausoleum (25-50 CF; juju zombies 30-35 good ranking; west of Voralian, #1632).
pub(crate) fn mausoleum_area_spec() -> AreaSpec {
    let a = MAUSOLEUM_AREA_ID;
    dungeon_spec(DungeonSpecInput {
        area_id: a,
        display_name: "The Mausoleum",
        source_issue: 1657,
        extra_canon: &[1600, 1628],
        level: (25, 50),
        summary: "A vast tiered mausoleum west of the Voralian corridor whose galleries sink into \
            grave-cold vaults. Juju zombies (30-35 for the righteous) and worse things keep the dead.",
        slug: "mausoleum",
        silhouette: "tiered marble mausoleum sinking into black grave-galleries",
        extra_props: &["prop.crypt.sarcophagus", "prop.crypt.bone_reliquary"],
        notes: &[
            "Level band 25-50 and juju-zombie ranking (30-35 good) are factual (CF registry + #1657); \
                originalized name/lore only (#984).",
            "Sound-only undead perception (#1600) and crypt-echo acoustics (#1628) apply.",
        ],
        rooms: vec![
            room("room.mausoleum.portico", "Marble Portico", RoomKind::Gate,
                "The pillared entrance where grave-cold air spills out of the tomb.",
                RoomConcealment::GateChokepoint, &["npc.mausoleum.warden"]),
            room("room.mausoleum.gallery", "Gallery of Urns", RoomKind::Chamber,
                "Rows of funerary urns line a long gallery descending into the earth.",
                RoomConcealment::None, &["npc.mausoleum.juju_zombie"]),
            room("room.mausoleum.stair", "Grave Stair", RoomKind::Chamber,
                "A broad stair sinks toward the lower vaults; every echo returns twofold.",
                RoomConcealment::None, &[]),
            room("room.mausoleum.vaults", "Cold Vaults", RoomKind::Chamber,
                "Grave-cold vaults where juju zombies labor over the interred dead.",
                RoomConcealment::HiddenLayer, &["npc.mausoleum.juju_zombie", "npc.mausoleum.wraith"]),
            room("room.mausoleum.crypt_lord", "Crypt Lord's Sepulchre", RoomKind::Chamber,
                "The sepulchre of the mausoleum's undead lord, ringed with grave-lights.",
                RoomConcealment::None, &["npc.mausoleum.crypt_lord"]),
            room("room.mausoleum.treasury", "Sealed Treasury", RoomKind::Landmark,
                "A warded treasury of grave-hoarded wealth behind a bound door.",
                RoomConcealment::HiddenLayer, &[]),
        ],
        connections: vec![
            external("conn.mausoleum.to_voralian", "room.mausoleum.portico", VORALIAN_CORRIDOR_AREA_ID,
                ConnectionDirection::East, TravelKind::Road, ConnectionDiscovery::Visible),
            internal("conn.mausoleum.enter", a, "room.mausoleum.portico", "room.mausoleum.gallery",
                ConnectionDirection::In, TravelKind::Path),
            internal("conn.mausoleum.descend", a, "room.mausoleum.gallery", "room.mausoleum.stair",
                ConnectionDirection::Down, TravelKind::Descend),
            internal("conn.mausoleum.stair_down", a, "room.mausoleum.stair", "room.mausoleum.vaults",
                ConnectionDirection::Down, TravelKind::Stair),
            internal("conn.mausoleum.to_boss", a, "room.mausoleum.vaults",
                "room.mausoleum.crypt_lord", ConnectionDirection::In, TravelKind::Path),
            locked_internal("conn.mausoleum.treasury_door", a, "room.mausoleum.crypt_lord",
                "room.mausoleum.treasury", ConnectionDirection::In, TravelKind::Stair,
                "lock.mausoleum.treasury"),
            hidden_internal("conn.mausoleum.secret", a, "room.mausoleum.stair",
                "room.mausoleum.treasury", ConnectionDirection::Down, TravelKind::Descend,
                ConnectionDiscovery::Hidden),
        ],
    })
}

// #1657 Forgotten Crypts (6-30 CF; zombies/skeletons; beneath Arkham, #1641).
pub(crate) fn forgotten_crypts_area_spec() -> AreaSpec {
    let a = FORGOTTEN_CRYPTS_AREA_ID;
    dungeon_spec(DungeonSpecInput {
        area_id: a,
        display_name: "The Forgotten Crypts",
        source_issue: 1657,
        extra_canon: &[1600, 1628, 1641],
        level: (6, 30),
        summary: "The buried crypts beneath Arkham, long forgotten and full of restless zombies and \
            skeletons. A maze of collapsed passages descending toward a grave-priest's oratory.",
        slug: "forgotten_crypts",
        silhouette: "collapsed under-city crypts of broken passages beneath Arkham",
        extra_props: &["prop.crypt.collapsed_arch", "prop.crypt.bone_pile"],
        notes: &[
            "Level band 6-30 and zombie/skeleton roster are factual (CF registry + #1657); tied to \
                Arkham (#1641); originalized name/lore only (#984).",
            "Undead use sound-only perception (#1600); crypt-echo acoustics (#1628).",
        ],
        rooms: vec![
            room("room.forgotten_crypts.descent", "Forgotten Descent", RoomKind::Gate,
                "A caved-in stair beneath Arkham dropping into the forgotten crypts.",
                RoomConcealment::GateChokepoint, &["npc.forgotten_crypts.grave_ward"]),
            room("room.forgotten_crypts.passages", "Broken Passages", RoomKind::Intersection,
                "A junction of collapsed passages where skeletons rattle in the dust.",
                RoomConcealment::None, &["npc.forgotten_crypts.skeleton"]),
            room("room.forgotten_crypts.ossuary", "Ossuary", RoomKind::Chamber,
                "Walls of stacked bone; zombies claw free of the ossuary niches.",
                RoomConcealment::HiddenLayer, &["npc.forgotten_crypts.zombie"]),
            room("room.forgotten_crypts.flooded", "Flooded Undercrypt", RoomKind::Chamber,
                "A knee-deep flooded crypt where drowned dead drift in the black water.",
                RoomConcealment::HiddenLayer, &["npc.forgotten_crypts.drowned_dead"]),
            room("room.forgotten_crypts.oratory", "Grave-Priest's Oratory", RoomKind::Chamber,
                "The oratory of a long-dead grave-priest who still keeps his rites.",
                RoomConcealment::None, &["npc.forgotten_crypts.grave_priest"]),
            room("room.forgotten_crypts.vault", "Sealed Ossuary Vault", RoomKind::Landmark,
                "A bone-sealed vault of the crypt's oldest offerings.",
                RoomConcealment::HiddenLayer, &[]),
        ],
        connections: vec![
            external("conn.forgotten_crypts.to_arkham", "room.forgotten_crypts.descent", ARKHAM_AREA_ID,
                ConnectionDirection::Up, TravelKind::Stair, ConnectionDiscovery::Visible),
            internal("conn.forgotten_crypts.enter", a, "room.forgotten_crypts.descent",
                "room.forgotten_crypts.passages", ConnectionDirection::Down, TravelKind::Descend),
            internal("conn.forgotten_crypts.to_ossuary", a, "room.forgotten_crypts.passages",
                "room.forgotten_crypts.ossuary", ConnectionDirection::North, TravelKind::Path),
            internal("conn.forgotten_crypts.descend", a, "room.forgotten_crypts.ossuary",
                "room.forgotten_crypts.flooded", ConnectionDirection::Down, TravelKind::Descend),
            internal("conn.forgotten_crypts.to_boss", a, "room.forgotten_crypts.flooded",
                "room.forgotten_crypts.oratory", ConnectionDirection::In, TravelKind::Path),
            locked_internal("conn.forgotten_crypts.vault_door", a, "room.forgotten_crypts.oratory",
                "room.forgotten_crypts.vault", ConnectionDirection::In, TravelKind::Stair,
                "lock.forgotten_crypts.vault"),
            hidden_internal("conn.forgotten_crypts.secret", a, "room.forgotten_crypts.passages",
                "room.forgotten_crypts.vault", ConnectionDirection::Down, TravelKind::Descend,
                ConnectionDiscovery::Hidden),
        ],
    })
}

// #1657 Eil Shaeria (35-50 CF; ghasts good, shapeshifters 35-40 evil; far-east reach, #1632).
pub(crate) fn eil_shaeria_area_spec() -> AreaSpec {
    let a = EIL_SHAERIA_AREA_ID;
    dungeon_spec(DungeonSpecInput {
        area_id: a,
        display_name: "Eil Shaeria",
        source_issue: 1657,
        extra_canon: &[1600, 1628],
        level: (35, 50),
        summary: "A haunted reach in the far east where the veil is thin. Ghasts stalk the righteous; \
            shapeshifters (35-40) prey on the wicked amid mist-drowned barrows.",
        slug: "eil_shaeria",
        silhouette: "mist-drowned haunted reach of barrow-mounds under a thin veil",
        extra_props: &["prop.crypt.barrow_mound", "prop.crypt.veil_mist"],
        notes: &[
            "Level band 35-50, ghast (good) and shapeshifter (35-40 evil) rosters are factual \
                (CF registry + #1657); originalized name/lore only (#984).",
            "Undead sound-only perception (#1600); veil-echo acoustics (#1628).",
        ],
        rooms: vec![
            room("room.eil_shaeria.veil_gate", "Veil Gate", RoomKind::Gate,
                "Where the eastern road ends and the thin veil parts onto the haunted reach.",
                RoomConcealment::GateChokepoint, &["npc.eil_shaeria.veil_watcher"]),
            room("room.eil_shaeria.barrows", "Barrow Fields", RoomKind::Chamber,
                "Fog-wreathed barrow-mounds where ghasts rise at every step.",
                RoomConcealment::HiddenLayer, &["npc.eil_shaeria.ghast"]),
            room("room.eil_shaeria.mistways", "Mistways", RoomKind::Intersection,
                "Shifting mist-paths where shapeshifters wear the faces of the lost.",
                RoomConcealment::HiddenLayer, &["npc.eil_shaeria.shapeshifter"]),
            room("room.eil_shaeria.hollow", "Hollow Barrow", RoomKind::Chamber,
                "A great hollowed barrow sinking beneath the reach into old dark.",
                RoomConcealment::None, &["npc.eil_shaeria.ghast"]),
            room("room.eil_shaeria.veiled_lord", "The Veiled Lord's Barrow", RoomKind::Chamber,
                "The barrow of the reach's veiled lord, who wears a hundred stolen faces.",
                RoomConcealment::None, &["npc.eil_shaeria.veiled_lord"]),
            room("room.eil_shaeria.reliquary", "Veil Reliquary", RoomKind::Landmark,
                "A veil-warded reliquary of grave-silver behind a sealed barrow door.",
                RoomConcealment::HiddenLayer, &[]),
        ],
        connections: vec![
            external("conn.eil_shaeria.to_eaststride", "room.eil_shaeria.veil_gate",
                EASTSTRIDE_REACH_AREA_ID, ConnectionDirection::West, TravelKind::Road,
                ConnectionDiscovery::Visible),
            internal("conn.eil_shaeria.enter", a, "room.eil_shaeria.veil_gate",
                "room.eil_shaeria.barrows", ConnectionDirection::In, TravelKind::Path),
            internal("conn.eil_shaeria.to_mistways", a, "room.eil_shaeria.barrows",
                "room.eil_shaeria.mistways", ConnectionDirection::East, TravelKind::ConcealedTrail),
            internal("conn.eil_shaeria.descend", a, "room.eil_shaeria.mistways",
                "room.eil_shaeria.hollow", ConnectionDirection::Down, TravelKind::Descend),
            internal("conn.eil_shaeria.to_boss", a, "room.eil_shaeria.hollow",
                "room.eil_shaeria.veiled_lord", ConnectionDirection::In, TravelKind::Path),
            locked_internal("conn.eil_shaeria.reliquary_door", a, "room.eil_shaeria.veiled_lord",
                "room.eil_shaeria.reliquary", ConnectionDirection::In, TravelKind::Stair,
                "lock.eil_shaeria.reliquary"),
            hidden_internal("conn.eil_shaeria.secret", a, "room.eil_shaeria.mistways",
                "room.eil_shaeria.reliquary", ConnectionDirection::Down, TravelKind::Descend,
                ConnectionDiscovery::ConcealedTrail),
        ],
    })
}

// #1657 Ruins of Maethien (40-51 CF; nightwalkers; NW endgame undead ruin, #1632).
pub(crate) fn ruins_of_maethien_area_spec() -> AreaSpec {
    let a = RUINS_OF_MAETHIEN_AREA_ID;
    dungeon_spec(DungeonSpecInput {
        area_id: a,
        display_name: "The Ruins of Maethien",
        source_issue: 1657,
        extra_canon: &[1600, 1628],
        level: (40, 51),
        summary: "A fallen city in the northwest reaches, now an endgame undead ruin. Nightwalkers \
            stride its shattered halls beneath a starless dark. Its Past counterpart lies elsewhere.",
        slug: "ruins_of_maethien",
        silhouette: "shattered fallen city of toppled towers under a starless dark",
        extra_props: &["prop.crypt.toppled_column", "prop.crypt.grave_beacon"],
        notes: &[
            "Level band 40-51 and nightwalker roster are factual (CF registry + #1657); the Past \
                counterpart is authored by the Past issue; originalized name/lore only (#984).",
            "Undead sound-only perception (#1600); ruin-echo acoustics (#1628).",
        ],
        rooms: vec![
            room("room.ruins_of_maethien.gate", "Broken Gate", RoomKind::Gate,
                "The toppled gate of Maethien, where the northwest road dies in rubble.",
                RoomConcealment::GateChokepoint, &["npc.ruins_of_maethien.gate_shade"]),
            room("room.ruins_of_maethien.plaza", "Shattered Plaza", RoomKind::Intersection,
                "A ruined plaza of fallen statuary where nightwalkers gather in the gloom.",
                RoomConcealment::None, &["npc.ruins_of_maethien.nightwalker"]),
            room("room.ruins_of_maethien.halls", "Sunken Halls", RoomKind::Chamber,
                "Collapsed halls descending under the ruin, thick with grave-cold.",
                RoomConcealment::HiddenLayer, &["npc.ruins_of_maethien.nightwalker"]),
            room("room.ruins_of_maethien.undervault", "The Undervault", RoomKind::Chamber,
                "A vast undervault where the city's dead were interred en masse.",
                RoomConcealment::HiddenLayer, &["npc.ruins_of_maethien.grave_horror"]),
            room("room.ruins_of_maethien.throne", "The Nightwalker Throne", RoomKind::Chamber,
                "The throne of the ruin's nightwalker king, wreathed in starless dark.",
                RoomConcealment::None, &["npc.ruins_of_maethien.nightwalker_king"]),
            room("room.ruins_of_maethien.crypt_hoard", "The Crypt Hoard", RoomKind::Landmark,
                "The sealed hoard of a fallen city behind a king-warded door.",
                RoomConcealment::HiddenLayer, &[]),
        ],
        connections: vec![
            external("conn.ruins_of_maethien.to_nw", "room.ruins_of_maethien.gate",
                NORTHWEST_REACHES_AREA_ID, ConnectionDirection::North, TravelKind::Road,
                ConnectionDiscovery::Visible),
            internal("conn.ruins_of_maethien.enter", a, "room.ruins_of_maethien.gate",
                "room.ruins_of_maethien.plaza", ConnectionDirection::In, TravelKind::Path),
            internal("conn.ruins_of_maethien.descend", a, "room.ruins_of_maethien.plaza",
                "room.ruins_of_maethien.halls", ConnectionDirection::Down, TravelKind::Descend),
            internal("conn.ruins_of_maethien.deeper", a, "room.ruins_of_maethien.halls",
                "room.ruins_of_maethien.undervault", ConnectionDirection::Down, TravelKind::Stair),
            internal("conn.ruins_of_maethien.to_boss", a, "room.ruins_of_maethien.undervault",
                "room.ruins_of_maethien.throne", ConnectionDirection::In, TravelKind::Path),
            locked_internal("conn.ruins_of_maethien.hoard_door", a, "room.ruins_of_maethien.throne",
                "room.ruins_of_maethien.crypt_hoard", ConnectionDirection::In, TravelKind::Stair,
                "lock.ruins_of_maethien.hoard"),
            hidden_internal("conn.ruins_of_maethien.secret", a, "room.ruins_of_maethien.halls",
                "room.ruins_of_maethien.crypt_hoard", ConnectionDirection::Down, TravelKind::Descend,
                ConnectionDiscovery::Hidden),
        ],
    })
}
