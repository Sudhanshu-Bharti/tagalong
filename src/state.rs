//! XP, levels, and evolution chains.

use crate::sprite;
use std::fs;

pub fn load_xp(name: &str) -> u32 {
    let path = sprite::packs_dir().join(name).join("xp");
    fs::read_to_string(&path).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

pub fn save_xp(name: &str, xp: u32) {
    let path = sprite::packs_dir().join(name).join("xp");
    let _ = fs::write(&path, xp.to_string());
}

pub fn is_shiny(name: &str) -> bool {
    sprite::packs_dir().join(name).join("shiny").is_file()
}

pub fn level(xp: u32) -> u16 {
    // Level N requires (N-1)^2 * 10 XP.
    ((xp / 10) as f64).sqrt() as u16 + 1
}

/// XP earned since the current level began, and how much that level takes in total.
pub fn progress(xp: u32) -> (u32, u32) {
    let done = level(xp) as u32 - 1;
    (xp - done * done * 10, (2 * done + 1) * 10)
}

/// What this Pokémon evolves into, and the level it needs. Names match pet folder names.
pub fn evolution(name: &str) -> Option<(&'static str, u16)> {
    EVOLUTIONS.iter().find(|(from, ..)| *from == name).map(|(_, to, at)| (*to, *at))
}

/// The whole line it belongs to, first form first, each with what it takes.
pub fn evolution_line(name: &str) -> Vec<(&str, String)> {
    let how = |to: &str| match EVOLUTIONS.iter().find(|e| e.1 == to) {
        Some(e) => (e.0, format!("Lv. {}", e.2)),
        None => STONES.iter().find(|s| s.2 == to).map_or(("", String::new()), |s| (s.0, s.1.to_owned())),
    };
    let mut line = vec![(name, how(name).1)];
    loop {
        let (from, _) = how(line[0].0);
        if from.is_empty() {
            break;
        }
        line.insert(0, (from, how(from).1));
    }
    while let Some((to, _)) = evolution(line[line.len() - 1].0) {
        line.push((to, how(to).1));
    }
    line
}

/// The stones that make it evolve, and into what.
pub fn stones(name: &str) -> Vec<(&'static str, &'static str)> {
    STONES.iter().filter(|s| s.0 == name).map(|s| (s.1, s.2)).collect()
}

/// The level at which something evolves into this one, or 0. Wild ones that need a stone count as Lv. 25.
pub fn evolves_at(name: &str) -> u16 {
    let by_stone = STONES.iter().any(|s| s.2 == name);
    EVOLUTIONS.iter().find(|(_, to, _)| *to == name).map_or(if by_stone { 25 } else { 0 }, |e| e.2)
}

/// XP at the start of a level.
pub fn xp_at(level: u16) -> u32 {
    (level as u32 - 1).pow(2) * 10
}

/// The evolved form keeps the XP, unless it already had more of its own.
pub fn carry_xp(xp: u32, into: &str) {
    save_xp(into, xp.max(load_xp(into)));
}

/// A Pokémon can Mega Evolve from this level on.
pub const MEGA_LEVEL: u16 = 50;

/// A stronger look a pet can take on for a while.
pub struct Mega {
    /// Its folder on SpriteCollab.
    pub form: u32,
    /// Shiny art exists too.
    pub shiny: bool,
    pub title: &'static str,
}

impl Mega {
    pub fn is_primal(&self) -> bool {
        self.title.starts_with("Primal")
    }
}

pub fn mega(name: &str) -> Option<Mega> {
    MEGAS.iter().find(|m| m.0 == name).map(|&(_, form, shiny, title)| Mega { form, shiny, title })
}

/// Whether its Mega form is downloaded, in the colours it needs.
pub fn has_mega_art(name: &str) -> bool {
    let dir = sprite::mega_dir(name);
    let shiny = is_shiny(name) && mega(name).is_some_and(|m| m.shiny);
    dir.join("AnimData.xml").is_file() && dir.join("shiny").is_file() == shiny
}

// (name, form, has shiny art, title). Every Mega and Primal form that SpriteCollab can make walk.
const MEGAS: &[(&str, u32, bool, &str)] = &[
    ("Charizard", 1, true, "Mega Charizard X"),
    ("Alakazam", 1, true, "Mega Alakazam"),
    ("Slowbro", 2, true, "Mega Slowbro"),
    ("Gengar", 1, true, "Mega Gengar"),
    ("Kangaskhan", 1, true, "Mega Kangaskhan"),
    ("Aerodactyl", 1, true, "Mega Aerodactyl"),
    ("Mewtwo", 2, true, "Mega Mewtwo Y"),
    ("Steelix", 1, true, "Mega Steelix"),
    ("Skarmory", 1, false, "Mega Skarmory"),
    ("Houndoom", 1, true, "Mega Houndoom"),
    ("Tyranitar", 1, false, "Mega Tyranitar"),
    ("Sceptile", 1, true, "Mega Sceptile"),
    ("Gardevoir", 1, true, "Mega Gardevoir"),
    ("Sableye", 1, true, "Mega Sableye"),
    ("Mawile", 1, true, "Mega Mawile"),
    ("Medicham", 1, false, "Mega Medicham"),
    ("Manectric", 1, true, "Mega Manectric"),
    ("Sharpedo", 1, true, "Mega Sharpedo"),
    ("Camerupt", 1, true, "Mega Camerupt"),
    ("Altaria", 1, true, "Mega Altaria"),
    ("Banette", 1, true, "Mega Banette"),
    ("Absol", 1, true, "Mega Absol"),
    ("Glalie", 1, true, "Mega Glalie"),
    ("Latias", 1, true, "Mega Latias"),
    ("Latios", 1, true, "Mega Latios"),
    ("Kyogre", 1, true, "Primal Kyogre"),
    ("Groudon", 1, true, "Primal Groudon"),
    ("Rayquaza", 1, true, "Mega Rayquaza"),
    ("Lopunny", 1, true, "Mega Lopunny"),
    ("Lucario", 1, true, "Mega Lucario"),
    ("Gallade", 1, true, "Mega Gallade"),
    ("Dialga", 2, false, "Primal Dialga"),
    ("Darkrai", 2, false, "Mega Darkrai"),
    ("Excadrill", 1, true, "Mega Excadrill"),
    ("Scrafty", 1, true, "Mega Scrafty"),
    ("Eelektross", 1, true, "Mega Eelektross"),
    ("Dragalge", 1, true, "Mega Dragalge"),
    ("Hawlucha", 1, true, "Mega Hawlucha"),
    ("Zygarde-50", 5, true, "Mega Zygarde"),
    ("Diancie", 1, true, "Mega Diancie"),
    ("Drampa", 1, true, "Mega Drampa"),
    ("Zeraora", 1, true, "Mega Zeraora"),
    ("Tatsugiri-curly", 3, true, "Mega Tatsugiri"),
];

// (from, to, level), from PokeAPI. Evolutions without a level in the games get a made-up one.
// One path each; other paths need a stone.
const EVOLUTIONS: &[(&str, &str, u16)] = &[
    ("Bulbasaur", "Ivysaur", 16),
    ("Ivysaur", "Venusaur", 32),
    ("Charmander", "Charmeleon", 16),
    ("Charmeleon", "Charizard", 36),
    ("Squirtle", "Wartortle", 16),
    ("Wartortle", "Blastoise", 36),
    ("Caterpie", "Metapod", 7),
    ("Metapod", "Butterfree", 10),
    ("Weedle", "Kakuna", 7),
    ("Kakuna", "Beedrill", 10),
    ("Pidgey", "Pidgeotto", 18),
    ("Pidgeotto", "Pidgeot", 36),
    ("Rattata", "Raticate", 20),
    ("Spearow", "Fearow", 20),
    ("Ekans", "Arbok", 22),
    ("Pikachu", "Raichu", 25),
    ("Sandshrew", "Sandslash", 22),
    ("Nidoran-f", "Nidorina", 16),
    ("Nidorina", "Nidoqueen", 25),
    ("Nidoran-m", "Nidorino", 16),
    ("Nidorino", "Nidoking", 25),
    ("Clefairy", "Clefable", 36),
    ("Vulpix", "Ninetales", 25),
    ("Jigglypuff", "Wigglytuff", 36),
    ("Zubat", "Golbat", 22),
    ("Golbat", "Crobat", 36),
    ("Oddish", "Gloom", 21),
    ("Gloom", "Vileplume", 30),
    ("Paras", "Parasect", 24),
    ("Venonat", "Venomoth", 31),
    ("Diglett", "Dugtrio", 26),
    ("Meowth", "Persian", 28),
    ("Psyduck", "Golduck", 33),
    ("Mankey", "Primeape", 28),
    ("Primeape", "Annihilape", 38),
    ("Growlithe", "Arcanine", 30),
    ("Poliwag", "Poliwhirl", 25),
    ("Poliwhirl", "Poliwrath", 35),
    ("Abra", "Kadabra", 16),
    ("Kadabra", "Alakazam", 36),
    ("Machop", "Machoke", 28),
    ("Machoke", "Machamp", 36),
    ("Bellsprout", "Weepinbell", 21),
    ("Weepinbell", "Victreebel", 30),
    ("Tentacool", "Tentacruel", 30),
    ("Geodude", "Graveler", 25),
    ("Graveler", "Golem", 36),
    ("Ponyta", "Rapidash", 40),
    ("Slowpoke", "Slowbro", 37),
    ("Magnemite", "Magneton", 30),
    ("Magneton", "Magnezone", 40),
    ("Doduo", "Dodrio", 31),
    ("Seel", "Dewgong", 34),
    ("Grimer", "Muk", 38),
    ("Shellder", "Cloyster", 30),
    ("Gastly", "Haunter", 25),
    ("Haunter", "Gengar", 36),
    ("Onix", "Steelix", 25),
    ("Drowzee", "Hypno", 26),
    ("Krabby", "Kingler", 28),
    ("Voltorb", "Electrode", 30),
    ("Exeggcute", "Exeggutor", 25),
    ("Cubone", "Marowak", 28),
    ("Lickitung", "Lickilicky", 25),
    ("Koffing", "Weezing", 35),
    ("Rhyhorn", "Rhydon", 42),
    ("Rhydon", "Rhyperior", 52),
    ("Chansey", "Blissey", 36),
    ("Tangela", "Tangrowth", 25),
    ("Horsea", "Seadra", 32),
    ("Seadra", "Kingdra", 42),
    ("Goldeen", "Seaking", 33),
    ("Staryu", "Starmie", 30),
    ("Scyther", "Scizor", 25),
    ("Electabuzz", "Electivire", 40),
    ("Magmar", "Magmortar", 40),
    ("Magikarp", "Gyarados", 20),
    ("Porygon", "Porygon2", 25),
    ("Omanyte", "Omastar", 40),
    ("Kabuto", "Kabutops", 40),
    ("Dratini", "Dragonair", 30),
    ("Dragonair", "Dragonite", 55),
    ("Chikorita", "Bayleef", 16),
    ("Bayleef", "Meganium", 32),
    ("Cyndaquil", "Quilava", 14),
    ("Quilava", "Typhlosion", 36),
    ("Totodile", "Croconaw", 18),
    ("Croconaw", "Feraligatr", 30),
    ("Sentret", "Furret", 15),
    ("Hoothoot", "Noctowl", 20),
    ("Ledyba", "Ledian", 18),
    ("Spinarak", "Ariados", 22),
    ("Chinchou", "Lanturn", 27),
    ("Pichu", "Pikachu", 15),
    ("Cleffa", "Clefairy", 15),
    ("Igglybuff", "Jigglypuff", 15),
    ("Togepi", "Togetic", 15),
    ("Togetic", "Togekiss", 36),
    ("Natu", "Xatu", 25),
    ("Mareep", "Flaaffy", 15),
    ("Flaaffy", "Ampharos", 30),
    ("Marill", "Azumarill", 18),
    ("Hoppip", "Skiploom", 18),
    ("Skiploom", "Jumpluff", 27),
    ("Aipom", "Ambipom", 25),
    ("Sunkern", "Sunflora", 25),
    ("Yanma", "Yanmega", 25),
    ("Wooper", "Quagsire", 20),
    ("Murkrow", "Honchkrow", 25),
    ("Misdreavus", "Mismagius", 25),
    ("Girafarig", "Farigiraf", 25),
    ("Pineco", "Forretress", 31),
    ("Dunsparce", "Dudunsparce-two-segment", 25),
    ("Gligar", "Gliscor", 25),
    ("Snubbull", "Granbull", 23),
    ("Sneasel", "Weavile", 25),
    ("Teddiursa", "Ursaring", 30),
    ("Ursaring", "Ursaluna", 40),
    ("Slugma", "Magcargo", 38),
    ("Swinub", "Piloswine", 33),
    ("Piloswine", "Mamoswine", 43),
    ("Remoraid", "Octillery", 25),
    ("Houndour", "Houndoom", 24),
    ("Phanpy", "Donphan", 25),
    ("Porygon2", "Porygon-z", 36),
    ("Stantler", "Wyrdeer", 25),
    ("Tyrogue", "Hitmonlee", 20),
    ("Smoochum", "Jynx", 30),
    ("Elekid", "Electabuzz", 30),
    ("Magby", "Magmar", 30),
    ("Larvitar", "Pupitar", 30),
    ("Pupitar", "Tyranitar", 55),
    ("Treecko", "Grovyle", 16),
    ("Grovyle", "Sceptile", 36),
    ("Torchic", "Combusken", 16),
    ("Combusken", "Blaziken", 36),
    ("Mudkip", "Marshtomp", 16),
    ("Marshtomp", "Swampert", 36),
    ("Poochyena", "Mightyena", 18),
    ("Zigzagoon", "Linoone", 20),
    ("Wurmple", "Silcoon", 7),
    ("Silcoon", "Beautifly", 10),
    ("Cascoon", "Dustox", 10),
    ("Lotad", "Lombre", 14),
    ("Lombre", "Ludicolo", 30),
    ("Seedot", "Nuzleaf", 14),
    ("Nuzleaf", "Shiftry", 30),
    ("Taillow", "Swellow", 22),
    ("Wingull", "Pelipper", 25),
    ("Ralts", "Kirlia", 20),
    ("Kirlia", "Gardevoir", 30),
    ("Surskit", "Masquerain", 22),
    ("Shroomish", "Breloom", 23),
    ("Slakoth", "Vigoroth", 18),
    ("Vigoroth", "Slaking", 36),
    ("Nincada", "Ninjask", 20),
    ("Whismur", "Loudred", 20),
    ("Loudred", "Exploud", 40),
    ("Makuhita", "Hariyama", 24),
    ("Azurill", "Marill", 15),
    ("Nosepass", "Probopass", 25),
    ("Skitty", "Delcatty", 25),
    ("Aron", "Lairon", 32),
    ("Lairon", "Aggron", 42),
    ("Meditite", "Medicham", 37),
    ("Electrike", "Manectric", 26),
    ("Roselia", "Roserade", 36),
    ("Gulpin", "Swalot", 26),
    ("Carvanha", "Sharpedo", 30),
    ("Wailmer", "Wailord", 40),
    ("Numel", "Camerupt", 33),
    ("Spoink", "Grumpig", 32),
    ("Trapinch", "Vibrava", 35),
    ("Vibrava", "Flygon", 45),
    ("Cacnea", "Cacturne", 32),
    ("Swablu", "Altaria", 35),
    ("Barboach", "Whiscash", 30),
    ("Corphish", "Crawdaunt", 30),
    ("Baltoy", "Claydol", 36),
    ("Lileep", "Cradily", 40),
    ("Anorith", "Armaldo", 40),
    ("Feebas", "Milotic", 25),
    ("Shuppet", "Banette", 37),
    ("Duskull", "Dusclops", 37),
    ("Dusclops", "Dusknoir", 47),
    ("Wynaut", "Wobbuffet", 15),
    ("Snorunt", "Glalie", 42),
    ("Spheal", "Sealeo", 32),
    ("Sealeo", "Walrein", 44),
    ("Clamperl", "Huntail", 25),
    ("Bagon", "Shelgon", 30),
    ("Shelgon", "Salamence", 50),
    ("Beldum", "Metang", 20),
    ("Metang", "Metagross", 45),
    ("Turtwig", "Grotle", 18),
    ("Grotle", "Torterra", 32),
    ("Chimchar", "Monferno", 14),
    ("Monferno", "Infernape", 36),
    ("Piplup", "Prinplup", 16),
    ("Prinplup", "Empoleon", 36),
    ("Starly", "Staravia", 14),
    ("Staravia", "Staraptor", 34),
    ("Bidoof", "Bibarel", 15),
    ("Kricketot", "Kricketune", 10),
    ("Shinx", "Luxio", 15),
    ("Luxio", "Luxray", 30),
    ("Budew", "Roselia", 15),
    ("Cranidos", "Rampardos", 30),
    ("Shieldon", "Bastiodon", 30),
    ("Burmy", "Wormadam-plant", 20),
    ("Combee", "Vespiquen", 21),
    ("Buizel", "Floatzel", 26),
    ("Cherubi", "Cherrim", 25),
    ("Shellos", "Gastrodon", 30),
    ("Drifloon", "Drifblim", 28),
    ("Buneary", "Lopunny", 25),
    ("Glameow", "Purugly", 38),
    ("Chingling", "Chimecho", 15),
    ("Stunky", "Skuntank", 34),
    ("Bronzor", "Bronzong", 33),
    ("Bonsly", "Sudowoodo", 15),
    ("Mime-jr", "Mr-mime", 15),
    ("Happiny", "Chansey", 15),
    ("Gible", "Gabite", 24),
    ("Gabite", "Garchomp", 48),
    ("Munchlax", "Snorlax", 15),
    ("Riolu", "Lucario", 15),
    ("Hippopotas", "Hippowdon", 34),
    ("Skorupi", "Drapion", 40),
    ("Croagunk", "Toxicroak", 37),
    ("Finneon", "Lumineon", 31),
    ("Mantyke", "Mantine", 15),
    ("Snover", "Abomasnow", 40),
    ("Snivy", "Servine", 17),
    ("Servine", "Serperior", 36),
    ("Tepig", "Pignite", 17),
    ("Pignite", "Emboar", 36),
    ("Oshawott", "Dewott", 17),
    ("Dewott", "Samurott", 36),
    ("Patrat", "Watchog", 20),
    ("Lillipup", "Herdier", 16),
    ("Herdier", "Stoutland", 32),
    ("Purrloin", "Liepard", 20),
    ("Pansage", "Simisage", 25),
    ("Pansear", "Simisear", 25),
    ("Panpour", "Simipour", 25),
    ("Munna", "Musharna", 25),
    ("Pidove", "Tranquill", 21),
    ("Tranquill", "Unfezant", 32),
    ("Blitzle", "Zebstrika", 27),
    ("Roggenrola", "Boldore", 25),
    ("Boldore", "Gigalith", 36),
    ("Woobat", "Swoobat", 25),
    ("Drilbur", "Excadrill", 31),
    ("Timburr", "Gurdurr", 25),
    ("Gurdurr", "Conkeldurr", 36),
    ("Tympole", "Palpitoad", 25),
    ("Palpitoad", "Seismitoad", 36),
    ("Sewaddle", "Swadloon", 20),
    ("Swadloon", "Leavanny", 30),
    ("Venipede", "Whirlipede", 22),
    ("Whirlipede", "Scolipede", 30),
    ("Cottonee", "Whimsicott", 25),
    ("Petilil", "Lilligant", 25),
    ("Sandile", "Krokorok", 29),
    ("Krokorok", "Krookodile", 40),
    ("Darumaka", "Darmanitan-standard", 35),
    ("Dwebble", "Crustle", 34),
    ("Scraggy", "Scrafty", 39),
    ("Yamask", "Cofagrigus", 34),
    ("Tirtouga", "Carracosta", 37),
    ("Archen", "Archeops", 37),
    ("Trubbish", "Garbodor", 36),
    ("Zorua", "Zoroark", 30),
    ("Minccino", "Cinccino", 25),
    ("Gothita", "Gothorita", 32),
    ("Gothorita", "Gothitelle", 41),
    ("Solosis", "Duosion", 32),
    ("Duosion", "Reuniclus", 41),
    ("Ducklett", "Swanna", 35),
    ("Vanillite", "Vanillish", 35),
    ("Vanillish", "Vanilluxe", 47),
    ("Deerling", "Sawsbuck", 34),
    ("Karrablast", "Escavalier", 25),
    ("Foongus", "Amoonguss", 39),
    ("Frillish-male", "Jellicent-male", 40),
    ("Joltik", "Galvantula", 36),
    ("Ferroseed", "Ferrothorn", 40),
    ("Klink", "Klang", 38),
    ("Klang", "Klinklang", 49),
    ("Tynamo", "Eelektrik", 39),
    ("Eelektrik", "Eelektross", 49),
    ("Elgyem", "Beheeyem", 42),
    ("Litwick", "Lampent", 41),
    ("Lampent", "Chandelure", 50),
    ("Axew", "Fraxure", 38),
    ("Fraxure", "Haxorus", 48),
    ("Cubchoo", "Beartic", 37),
    ("Shelmet", "Accelgor", 25),
    ("Mienfoo", "Mienshao", 50),
    ("Golett", "Golurk", 43),
    ("Pawniard", "Bisharp", 52),
    ("Bisharp", "Kingambit", 62),
    ("Rufflet", "Braviary", 54),
    ("Vullaby", "Mandibuzz", 54),
    ("Deino", "Zweilous", 50),
    ("Zweilous", "Hydreigon", 64),
    ("Larvesta", "Volcarona", 59),
    ("Chespin", "Quilladin", 16),
    ("Quilladin", "Chesnaught", 36),
    ("Fennekin", "Braixen", 16),
    ("Braixen", "Delphox", 36),
    ("Froakie", "Frogadier", 16),
    ("Frogadier", "Greninja", 36),
    ("Bunnelby", "Diggersby", 20),
    ("Fletchling", "Fletchinder", 17),
    ("Fletchinder", "Talonflame", 35),
    ("Scatterbug", "Spewpa", 9),
    ("Spewpa", "Vivillon", 12),
    ("Litleo", "Pyroar-male", 35),
    ("Flabebe", "Floette", 19),
    ("Floette", "Florges", 36),
    ("Skiddo", "Gogoat", 32),
    ("Pancham", "Pangoro", 32),
    ("Espurr", "Meowstic-male", 25),
    ("Honedge", "Doublade", 35),
    ("Doublade", "Aegislash-shield", 45),
    ("Spritzee", "Aromatisse", 25),
    ("Swirlix", "Slurpuff", 25),
    ("Inkay", "Malamar", 30),
    ("Binacle", "Barbaracle", 39),
    ("Skrelp", "Dragalge", 48),
    ("Clauncher", "Clawitzer", 37),
    ("Helioptile", "Heliolisk", 25),
    ("Tyrunt", "Tyrantrum", 39),
    ("Amaura", "Aurorus", 39),
    ("Goomy", "Sliggoo", 40),
    ("Sliggoo", "Goodra", 50),
    ("Phantump", "Trevenant", 25),
    ("Pumpkaboo-average", "Gourgeist-average", 25),
    ("Bergmite", "Avalugg", 37),
    ("Noibat", "Noivern", 48),
    ("Rowlet", "Dartrix", 17),
    ("Dartrix", "Decidueye", 34),
    ("Litten", "Torracat", 17),
    ("Torracat", "Incineroar", 34),
    ("Popplio", "Brionne", 17),
    ("Brionne", "Primarina", 34),
    ("Pikipek", "Trumbeak", 14),
    ("Trumbeak", "Toucannon", 28),
    ("Yungoos", "Gumshoos", 20),
    ("Grubbin", "Charjabug", 20),
    ("Charjabug", "Vikavolt", 35),
    ("Crabrawler", "Crabominable", 25),
    ("Cutiefly", "Ribombee", 25),
    ("Rockruff", "Lycanroc-midday", 25),
    ("Mareanie", "Toxapex", 38),
    ("Mudbray", "Mudsdale", 30),
    ("Dewpider", "Araquanid", 22),
    ("Fomantis", "Lurantis", 34),
    ("Morelull", "Shiinotic", 24),
    ("Salandit", "Salazzle", 33),
    ("Stufful", "Bewear", 27),
    ("Bounsweet", "Steenee", 18),
    ("Steenee", "Tsareena", 36),
    ("Wimpod", "Golisopod", 30),
    ("Sandygast", "Palossand", 42),
    ("Type-null", "Silvally", 25),
    ("Jangmo-o", "Hakamo-o", 35),
    ("Hakamo-o", "Kommo-o", 45),
    ("Cosmog", "Cosmoem", 43),
    ("Cosmoem", "Solgaleo", 53),
    ("Poipole", "Naganadel", 25),
    ("Meltan", "Melmetal", 25),
    ("Grookey", "Thwackey", 16),
    ("Thwackey", "Rillaboom", 35),
    ("Scorbunny", "Raboot", 16),
    ("Raboot", "Cinderace", 35),
    ("Sobble", "Drizzile", 16),
    ("Drizzile", "Inteleon", 35),
    ("Skwovet", "Greedent", 24),
    ("Rookidee", "Corvisquire", 18),
    ("Corvisquire", "Corviknight", 38),
    ("Blipbug", "Dottler", 10),
    ("Dottler", "Orbeetle", 30),
    ("Nickit", "Thievul", 18),
    ("Gossifleur", "Eldegoss", 20),
    ("Wooloo", "Dubwool", 24),
    ("Chewtle", "Drednaw", 22),
    ("Yamper", "Boltund", 25),
    ("Rolycoly", "Carkol", 18),
    ("Carkol", "Coalossal", 34),
    ("Applin", "Flapple", 25),
    ("Silicobra", "Sandaconda", 36),
    ("Arrokuda", "Barraskewda", 26),
    ("Toxel", "Toxtricity-amped", 30),
    ("Sizzlipede", "Centiskorch", 28),
    ("Clobbopus", "Grapploct", 35),
    ("Sinistea", "Polteageist", 25),
    ("Hatenna", "Hattrem", 32),
    ("Hattrem", "Hatterene", 42),
    ("Impidimp", "Morgrem", 32),
    ("Morgrem", "Grimmsnarl", 42),
    ("Milcery", "Alcremie", 25),
    ("Snom", "Frosmoth", 30),
    ("Cufant", "Copperajah", 34),
    ("Duraludon", "Archaludon", 25),
    ("Dreepy", "Drakloak", 50),
    ("Drakloak", "Dragapult", 60),
    ("Kubfu", "Urshifu-single-strike", 25),
    ("Sprigatito", "Floragato", 16),
    ("Floragato", "Meowscarada", 36),
    ("Fuecoco", "Crocalor", 16),
    ("Crocalor", "Skeledirge", 36),
    ("Quaxly", "Quaxwell", 16),
    ("Quaxwell", "Quaquaval", 36),
    ("Lechonk", "Oinkologne-male", 18),
    ("Tarountula", "Spidops", 15),
    ("Nymble", "Lokix", 24),
    ("Pawmi", "Pawmo", 18),
    ("Pawmo", "Pawmot", 32),
    ("Tandemaus", "Maushold-family-of-four", 25),
    ("Fidough", "Dachsbun", 26),
    ("Smoliv", "Dolliv", 25),
    ("Dolliv", "Arboliva", 35),
    ("Nacli", "Naclstack", 24),
    ("Naclstack", "Garganacl", 38),
    ("Charcadet", "Armarouge", 30),
    ("Tadbulb", "Bellibolt", 30),
    ("Wattrel", "Kilowattrel", 25),
    ("Maschiff", "Mabosstiff", 30),
    ("Shroodle", "Grafaiai", 28),
    ("Bramblin", "Brambleghast", 30),
    ("Toedscool", "Toedscruel", 30),
    ("Capsakid", "Scovillain", 30),
    ("Rellor", "Rabsca", 30),
    ("Flittle", "Espathra", 35),
    ("Tinkatink", "Tinkatuff", 24),
    ("Tinkatuff", "Tinkaton", 38),
    ("Wiglett", "Wugtrio", 26),
    ("Finizen", "Palafin-zero", 38),
    ("Varoom", "Revavroom", 40),
    ("Glimmet", "Glimmora", 35),
    ("Greavard", "Houndstone", 30),
    ("Cetoddle", "Cetitan", 25),
    ("Frigibax", "Arctibax", 35),
    ("Arctibax", "Baxcalibur", 54),
    ("Gimmighoul", "Gholdengo", 25),
    ("Dipplin", "Hydrapple", 25),
    ("Poltchageist", "Sinistcha", 25),
];

// (from, stone, to), from PokeAPI, without those of regional forms. They work at any level.
pub const STONES: &[(&str, &str, &str)] = &[
    ("Pikachu", "Thunder Stone", "Raichu"),
    ("Nidorina", "Moon Stone", "Nidoqueen"),
    ("Nidorino", "Moon Stone", "Nidoking"),
    ("Clefairy", "Moon Stone", "Clefable"),
    ("Vulpix", "Fire Stone", "Ninetales"),
    ("Jigglypuff", "Moon Stone", "Wigglytuff"),
    ("Gloom", "Leaf Stone", "Vileplume"),
    ("Gloom", "Sun Stone", "Bellossom"),
    ("Growlithe", "Fire Stone", "Arcanine"),
    ("Poliwhirl", "Water Stone", "Poliwrath"),
    ("Weepinbell", "Leaf Stone", "Victreebel"),
    ("Magneton", "Thunder Stone", "Magnezone"),
    ("Shellder", "Water Stone", "Cloyster"),
    ("Exeggcute", "Leaf Stone", "Exeggutor"),
    ("Staryu", "Water Stone", "Starmie"),
    ("Eevee", "Water Stone", "Vaporeon"),
    ("Eevee", "Thunder Stone", "Jolteon"),
    ("Eevee", "Fire Stone", "Flareon"),
    ("Eevee", "Leaf Stone", "Leafeon"),
    ("Eevee", "Ice Stone", "Glaceon"),
    ("Eevee", "Sun Stone", "Espeon"),
    ("Eevee", "Moon Stone", "Umbreon"),
    ("Eevee", "Shiny Stone", "Sylveon"),
    ("Togetic", "Shiny Stone", "Togekiss"),
    ("Sunkern", "Sun Stone", "Sunflora"),
    ("Murkrow", "Dusk Stone", "Honchkrow"),
    ("Misdreavus", "Dusk Stone", "Mismagius"),
    ("Lombre", "Water Stone", "Ludicolo"),
    ("Nuzleaf", "Leaf Stone", "Shiftry"),
    ("Kirlia", "Dawn Stone", "Gallade"),
    ("Nosepass", "Thunder Stone", "Probopass"),
    ("Skitty", "Moon Stone", "Delcatty"),
    ("Roselia", "Shiny Stone", "Roserade"),
    ("Snorunt", "Dawn Stone", "Froslass"),
    ("Pansage", "Leaf Stone", "Simisage"),
    ("Pansear", "Fire Stone", "Simisear"),
    ("Panpour", "Water Stone", "Simipour"),
    ("Munna", "Moon Stone", "Musharna"),
    ("Cottonee", "Sun Stone", "Whimsicott"),
    ("Petilil", "Sun Stone", "Lilligant"),
    ("Minccino", "Shiny Stone", "Cinccino"),
    ("Eelektrik", "Thunder Stone", "Eelektross"),
    ("Lampent", "Dusk Stone", "Chandelure"),
    ("Floette", "Shiny Stone", "Florges"),
    ("Doublade", "Dusk Stone", "Aegislash-shield"),
    ("Helioptile", "Sun Stone", "Heliolisk"),
    ("Charjabug", "Thunder Stone", "Vikavolt"),
    ("Crabrawler", "Ice Stone", "Crabominable"),
    ("Tadbulb", "Thunder Stone", "Bellibolt"),
    ("Capsakid", "Fire Stone", "Scovillain"),
    ("Cetoddle", "Ice Stone", "Cetitan"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evolution_lines_are_whole_and_fit_the_pokedex() {
        let show = |name| evolution_line(name).iter().map(|(n, how)| format!("{n} {how}")).collect::<Vec<_>>().join(", ");
        let line = "Charmander , Charmeleon Lv. 16, Charizard Lv. 36";
        assert_eq!((show("Charmander").as_str(), show("Charizard").as_str(), show("Mew").as_str()), (line, line, "Mew "));
        assert_eq!(show("Jolteon"), "Eevee , Jolteon Thunder Stone");
        assert_eq!(show("Bellossom"), "Oddish , Gloom Lv. 21, Bellossom Sun Stone");
        assert!(EVOLUTIONS.iter().map(|e| e.1).chain(STONES.iter().map(|s| s.2)).all(|n| evolution_line(n).len() <= 3));
    }

    #[test]
    fn stones_give_eevee_eight_choices() {
        assert_eq!((stones("Eevee").len(), stones("Mew").len(), evolution("Eevee")), (8, 0, None));
        for (from, _, to) in STONES {
            for name in [from, to] {
                assert_eq!(crate::pokedex::lookup(name).map(|p| p.1).as_deref(), Some(*name));
            }
        }
    }

    #[test]
    fn every_evolution_names_a_pokemon_that_can_be_fetched() {
        for (from, to, _) in EVOLUTIONS {
            for name in [from, to] {
                assert_eq!(crate::pokedex::lookup(name).map(|p| p.1).as_deref(), Some(*name));
            }
        }
    }

    #[test]
    fn megas_are_known_pokemon_that_do_not_evolve_further() {
        for (name, ..) in MEGAS {
            assert_eq!(crate::pokedex::lookup(name).map(|p| p.1).as_deref(), Some(*name));
            // Evolving while Mega would leave the pet with the wrong look.
            assert!(evolution(name).is_none(), "{name}");
        }
        assert!(mega("Groudon").unwrap().is_primal() && !mega("Lucario").unwrap().is_primal());
    }

    #[test]
    fn progress_restarts_at_each_level() {
        assert_eq!((level(0), progress(0)), (1, (0, 10)));
        assert_eq!((level(9), progress(9)), (1, (9, 10)));
        assert_eq!((level(10), progress(10)), (2, (0, 30)));
        assert_eq!((level(259), progress(259)), (6, (9, 110)));
        assert!((1..=100).all(|n| progress(xp_at(n)).0 == 0 && level(xp_at(n)) == n));
    }
}
