# tagalong

A tiny desktop pet that walks along your taskbar. When the taskbar is hidden it walks along the
bottom of the screen, and rides up and down as the taskbar slides.

```
cargo build --release
tagalong fetch pikachu       # download a Pokémon
tagalong                     # run the last one you picked
```

On first launch it fetches Pikachu automatically.

| | Windows | macOS / Linux |
|---|---|---|
| Left-click | hop | hop |
| See level, XP and next evolution | hover | no |
| Choose a pet | tray icon menu | right-click for the next one |
| Fetch new | tray icon → Fetch Pokémon… | `tagalong fetch <name>` |
| Quit | tray icon menu | middle-click |
| System tray icon | yes (Pokéball) | no |
| Walks on the taskbar | yes | no, on the screen edge |
| Hides for full-screen apps | yes | no |

## Pokémon (Gen 1–9, all 1025)

```
tagalong fetch pikachu       # by name
tagalong fetch 6             # by Pokédex number
tagalong search eevee        # find by partial name
tagalong list                # show installed pets
```

Sprites come from [SpriteCollab](https://github.com/PMDCollab/SpriteCollab) (CC BY-NC 4.0).
Downloaded on demand via curl, not bundled. Right-click the pet to switch.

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
- `fetch.rs`: downloads from SpriteCollab via curl
- `win.rs`: native Windows window; `other.rs`: macOS and Linux via winit
