# tagalong

A tiny desktop pet that walks along your taskbar. When the taskbar is hidden it walks along the
bottom of the screen, and rides up and down as the taskbar slides.

```
cargo build --release
tagalong fetch pikachu       # download a Pokémon
tagalong                     # run the pets that were out last time
```

On first launch it fetches Pikachu automatically.

| | Windows | macOS / Linux |
|---|---|---|
| Left-click | hop | hop, +10 XP |
| Battle and catch wild Pokémon | yes | no |
| See level, XP and next evolution | hover | no |
| Pick up and drop | drag | no |
| Evolve at the right level | yes | no |
| Choose pets | Pokédex or tray icon menu, up to 6 at once | right-click for the next one |
| Send a pet home | right-click it | no |
| Mega Evolve | right-click a pet at Lv. 50 | no |
| Get new ones | catch them | `tagalong fetch <name>` |
| Start with the computer | tray icon menu | no |
| Quit | tray icon menu | middle-click |
| System tray icon | yes (Pokéball) | no |
| Walks on the taskbar | yes | no, on the screen edge |
| Hides for full-screen apps and when locked | yes, and earns no XP meanwhile | no |

## Pokédex (Windows)

Tray icon → Pokédex… shows every Pokémon: yours in colour with their level, the rest as silhouettes.
Click one of yours to bring it out or send it home, or any other to track it: every second wild
Pokémon is then the tracked one. The footer shows types, stats and weaknesses. Type to search.

## Wild Pokémon (Windows)

Every 20 to 40 minutes that you are at the computer, a wild Pokémon walks in as a shadow. It leaves
after two minutes if you ignore it.

1. Hover over it to see its type, and click it to battle. Your nearest pet runs up to it, so drag
   another one closer to choose that one. Types, stats and levels decide, as in the games.
2. If your pet wins, it earns XP, and you can throw up to three Pokéballs by clicking.
3. Rare Pokémon break free more often. Ghost and Dark types only come out from 8 pm to 6 am.

Its level is close to that of your strongest pet that is out.

## Levels

A pet earns 1 XP every 10 seconds, and enough for about one and a half levels by beating a wild
Pokémon of its own level. Evolving keeps its XP. One Pokémon in 20 is shiny, and a shiny stays shiny when it evolves.

## Mega Evolution (Windows)

40 Pokémon can Mega Evolve, and Groudon, Kyogre and Dialga have a Primal form. From level 50,
right-click one to change it for 5 minutes. Level and XP stay the same. The Pokédex marks them
"Mega" or "Primal", in yellow once you have done it.

## Pokémon (Gen 1–9)

```
tagalong fetch pikachu       # by name
tagalong fetch 6             # by Pokédex number
tagalong search eevee        # find by partial name
tagalong list                # show installed pets
```

Types, stats and catch rates (`src/species.csv`) come from [PokeAPI](https://pokeapi.co).
Sprites come from [SpriteCollab](https://github.com/PMDCollab/SpriteCollab) (CC BY-NC 4.0).
Sprites are downloaded on demand. Only the Pokédex silhouettes, made from them, are bundled
(`src/silhouettes.png`, same licence). About 40 of the 1025 Pokémon have no sprites there yet.

## Adding custom pets

Put each pet in its own folder. The folder name is what the menu shows.

```
~/.tagalong/pets/<name>/
  AnimData.xml
  Walk-Anim.png     required
  Idle-Anim.png     optional
  Sleep-Anim.png    optional
```

`AnimData.xml` has one `<Anim>` per animation with `Name`, `FrameWidth`, `FrameHeight` and
`Durations` (in 1/60 s), or `Name` and `CopyOf`. Sheets have frames across and directions down:
either eight rows (row 3 faces right, row 7 faces left) or one row that faces right.

## Code

- `brain.rs`: what the pet does and where; no OS calls
- `sprite.rs`: loads sprite packs from `~/.tagalong/pets/`
- `pokedex.rs`: all 1025 Pokémon names for search/fetch
- `fetch.rs`: downloads from SpriteCollab
- `state.rs`: XP, levels, shinies and evolutions
- `wild.rs`: rules for wild Pokémon, battles and catching; no OS calls
- `encounter.rs`: wild Pokémon on screen on Windows
- `dex.rs`: the Pokédex window on Windows
- `win.rs`: native Windows window; `other.rs`: macOS and Linux via winit
