# tagalong

Tiny Pokémon that walk along your Windows taskbar, battle wild ones and grow with you while you work.

![Lucario battles a wild Gengar above the taskbar with sparks and shadow flames, then catches it with a Pokéball. It is a shiny one.](assets/battle.gif)

- **Wild Pokémon** walk in as shadows. Battle them, throw a Pokéball, and they join you.
- **984 to collect**, from all nine generations. Some are shiny, some only come out at night.
- **They grow**: levels, evolutions, and Mega Evolution from level 50.
- **They find things**: evolution stones, better balls, berries and Rare Candies.
- **They feel alive**: they nap, stretch, eat, trip and look at your mouse when it comes near.
- **Or skip the game**: in creative mode, pick any Pokémon right away.
- **A present for everyone**: Classic Pikachu, as round as in the first games.
- **They stay out of the way**: no sounds, just a small message when one grows. They hide during full-screen
  apps, and four pets take about 1% of one processor core and 15 MB of memory.

## Install on Windows

Open **Terminal** or **PowerShell** from the Start menu, paste this line and press Enter:

```powershell
powershell -c "irm https://raw.githubusercontent.com/Sudhanshu-Bharti/tagalong/main/install.ps1 | iex"
```

It downloads the latest version, adds it to the Start menu and starts it. No administrator rights
needed.
[See what the script does](install.ps1), or [download the program yourself](https://github.com/Sudhanshu-Bharti/tagalong/releases/latest/download/tagalong.exe).

Pikachu comes out first. Everything else is in the Pokéball icon next to the clock.

**Updates:** from v0.13.0 on, tagalong updates by itself. It asks GitHub for a new version once a day, and installs it once
you have been away from the computer for five minutes. If the new version does not start, the old one comes back.
To get it sooner, click "Update to …" at the top of the tray icon menu. v0.9.0 to v0.12.0 only have that
menu entry; for older ones, run the line above again. Your pets and XP are always kept, and nothing about you or your pets is sent.

> If you download the program yourself, Windows may say it does not know it, because it is not signed.
> Choose **More info**, then **Run anyway**. GitHub builds every version after v0.7.0 from this code; check
> yours with `gh attestation verify tagalong.exe --repo Sudhanshu-Bharti/tagalong`.

## Everyday life

What a pet does depends on its art. All of them walk, nap, hop and show their moves, and turn to your
mouse when they have pictures from the side. About 200, such as Pikachu, Eevee and Charmander, have more:
they stretch after a nap, eat, sit down, nod to each other, get a fright when you wake them, and
fall over when you drop them.

Hover over a pet to see its face. It changes with its mood: joyful after a win, dizzy after a loss,
determined when a wild Pokémon is around.

## Classic Pikachu

![The round Classic Pikachu skips along the taskbar, winks, hops, eats, naps and dances](assets/classic.gif)

Everyone gets this special edition without catching it. It is first in the Pokédex, in the game and in creative
mode. It levels up and battles like Pikachu, but never evolves.

## Pokédex

![The Pokédex: a party row, a grid of collected Pokémon and silhouettes, and details about Charizard](assets/pokedex.png)

Tray icon → Pokédex… shows every Pokémon: yours in colour with their level, the rest as silhouettes.
Click one to see its types, weaknesses, stats and evolutions. The button below brings it out, sends it
home, or tracks it: every second wild Pokémon is then the tracked one. Double-clicking does the same.
Search by name or number, filter by type or region, and sort by level or newest.

## Creative mode (Windows)

![The Pokédex in creative mode, with every Pokémon in colour](assets/creative.png)

Tray icon → **Creative mode**. Every Pokémon is then in the Pokédex in colour: double-click one, and it is
downloaded and comes out. Up to 6 at once, and Mega forms by right-clicking a pet. There are no wild
Pokémon, levels or items.

Choose Creative mode again to go back to the game. Each mode has its own party, and your caught Pokémon, XP and bag
stay as they were.

## Wild Pokémon (Windows)

Every 20 to 40 minutes that you are at the computer, a wild Pokémon walks in as a shadow. It leaves
after two minutes if you ignore it.

1. Hover over it to see its type, and click it to battle. Your nearest pet runs up to it, so drag
   another one closer to choose that one. Types, stats and levels decide, as in the games.
2. If your pet wins, it earns XP, and you can throw up to three Pokéballs by clicking.
3. Rare Pokémon break free more often. Ghost and Dark types only come out from 8 pm to 6 am.
4. Two out of three beaten ones drop something for your bag.

Its level is close to that of your strongest pet that is out.

## Bag (Windows)

The bag is next to the main button in the Pokédex.

| | |
|---|---|
| Evolution stones | choose what a pet becomes, at any level. Eevee has eight choices and evolves only this way |
| Rare Candy | one level up |
| Oran Berry | gets your pet back up when it would lose, once per battle |
| Razz Berry | makes a beaten wild Pokémon easier to catch |
| Great and Ultra Ball | hold 1.5 times and twice as often as a Pokéball |

Choose stones and candies in the bag, with a pet that is out selected. Right-click a beaten wild Pokémon for
the last three.

## Special days (Windows)

- One day a week, Monday to Friday, a legendary Pokémon is around. About every second visitor is one, until you beat one.
- Every weekend, one type turns up more often.

The Pokédex says so at the bottom when you open it.

## Levels

A pet earns 1 XP every 10 seconds, and enough for about one and a half levels by beating a wild
Pokémon of its own level. Evolving keeps its XP. One Pokémon in 20 is shiny, and a shiny stays shiny when it evolves.

## Mega Evolution (Windows)

40 Pokémon can Mega Evolve, and Groudon, Kyogre and Dialga have a Primal form. From level 50,
right-click one to change it for 5 minutes. Level and XP stay the same. The Pokédex marks them
"Mega" or "Primal", in yellow once you have done it.

## What works where

macOS and Linux have a simple version: pets that walk along the bottom of the screen.

| | Windows | macOS / Linux |
|---|---|---|
| Left-click | hop | hop, +10 XP |
| Battle and catch wild Pokémon | yes | no |
| See level, XP and next evolution | hover | no |
| Pick up and drop | drag | no |
| Evolve at the right level | yes | no |
| Choose pets | Pokédex or tray icon menu, up to 6 at once | right-click for the next one |
| Send a pet home | right-click it | no |
| Mega Evolve | right-click a pet at Lv. 50, or any time in creative mode | no |
| Creative mode | tray icon menu | not needed: `tagalong fetch` gets any Pokémon |
| Get new ones | catch them | `tagalong fetch <name>` |
| Items and special days | yes | no |
| Update from the menu | yes | no |
| Start with the computer | tray icon menu | no |
| Quit | tray icon menu | middle-click |
| System tray icon | yes (Pokéball) | no |
| Walks on the taskbar | yes | no, on the screen edge |
| Hides for full-screen apps and when locked | yes, and earns no XP meanwhile | no |

## Problems and ideas

Tray icon → Report a problem… opens a short form on GitHub, where you need an account. Ideas are
[welcome too](https://github.com/Sudhanshu-Bharti/tagalong/issues/new/choose).

## Uninstall

In PowerShell:

```powershell
taskkill /IM tagalong.exe
Start-Sleep 2
Remove-Item "$env:LOCALAPPDATA\Programs\tagalong" -Recurse
Remove-Item "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\tagalong.lnk"
Remove-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Run tagalong -ErrorAction SilentlyContinue
```

Your pets stay in the `.tagalong` folder in your user folder. Delete it too if you do not want them back.

## Building it yourself

You need [Rust](https://rustup.rs).

```
cargo build --release
```

The program also takes commands:

```
tagalong                     # run the pets that were out last time
tagalong fetch pikachu       # download a Pokémon, by name or number
tagalong search eevee        # find by partial name
tagalong list                # show installed pets
```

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
- `items.rs`: the bag and what is found after battles
- `update.rs`: newer versions from GitHub
- `encounter.rs`: wild Pokémon on screen on Windows
- `dex.rs`: the Pokédex window on Windows
- `win.rs`: native Windows window; `other.rs`: macOS and Linux via winit

## Credits and licence

This is an unofficial fan project, free and not for sale. It is not connected to Nintendo, Game Freak,
Creatures or The Pokémon Company. Pokémon and its characters are their trademarks.

- The code is under the [MIT licence](LICENSE).
- Classic Pikachu is drawn by Game Freak: its moves are made from the sprites of Pokémon Crystal, Gold and Silver, and its
  faces are from Pokémon Yellow. Neither licence here covers them.
- The other sprites are by the artists of [SpriteCollab](https://github.com/PMDCollab/SpriteCollab), under
  CC BY-NC 4.0, so not for commercial use. They are downloaded when needed. Only the silhouettes and the
  pictures on this page, made from them, are in this repository, under the same licence. About 40 of the
  1025 Pokémon have no sprites there yet.
- Types, stats, catch rates (`src/species.csv`) and evolution stones come from [PokeAPI](https://pokeapi.co).
