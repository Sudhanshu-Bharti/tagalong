#![cfg_attr(not(test), windows_subsystem = "windows")]
// The party, the card and evolving are only on Windows so far.
#![cfg_attr(not(windows), allow(dead_code))]

mod brain;
#[cfg(windows)]
mod dex;
mod effects;
mod fetch;
mod items;
mod pokedex;
mod sprite;
mod state;
#[cfg(windows)]
mod update;
mod wild;

#[cfg_attr(windows, path = "win.rs")]
#[cfg_attr(not(windows), path = "other.rs")]
mod platform;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("fetch") => {
            let query = args.get(2).map(|s| s.as_str()).unwrap_or_else(|| {
                eprintln!("Usage: tagalong fetch <pokemon-name-or-number>");
                std::process::exit(1);
            });
            match fetch::fetch(query, None) {
                Ok(name) => {
                    let shiny = if state::is_shiny(&name) { "shiny " } else { "" };
                    println!("Done! You got {shiny}{name}.");
                    let mut party = sprite::saved();
                    if party.len() < sprite::PARTY && !party.contains(&name) {
                        party.push(name);
                        sprite::save(&party);
                    }
                }
                Err(e) => { eprintln!("{e}"); std::process::exit(1); }
            }
        }
        Some("search") => {
            let query = args.get(2).map(|s| s.as_str()).unwrap_or("");
            if query.is_empty() {
                eprintln!("Usage: tagalong search <query>");
                std::process::exit(1);
            }
            let hits = pokedex::search(query);
            if hits.is_empty() {
                println!("No Pokémon match \"{query}\".");
            } else {
                for (id, name) in &hits {
                    println!("  #{id:<4} {name}");
                }
                println!("\nFetch one: tagalong fetch {}", hits[0].1.to_lowercase());
            }
        }
        Some("list") => {
            for name in sprite::names() {
                println!("  {name}");
            }
            println!("\nAdd more: tagalong fetch pikachu");
        }
        Some("help" | "--help" | "-h") => help(),
        _ => {
            let mut names: Vec<String> = args.iter().skip(1).filter(|a| !a.starts_with("--")).cloned().collect();
            if names.is_empty() {
                names = sprite::saved();
            }
            platform::run(&names);
        }
    }
}

fn help() {
    println!("tagalong - a tiny desktop pet\n");
    println!("Usage:");
    println!("  tagalong                    Run the pets that were out last time");
    println!("  tagalong <pet>...           Run specific pets");
    println!("  tagalong fetch <pokemon>    Download a Pokémon sprite");
    println!("  tagalong search <query>     Search Pokémon by name");
    println!("  tagalong list               List installed pets");
}
