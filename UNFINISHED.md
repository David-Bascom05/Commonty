# Unfinished: not to land

Mods named in a game's own config, and loaders. On #1449's older head `b981004a0`; never compiled. #1556 and #1559 have since added 13 games: look there first.

**In the code:** `core/games/core/src/catalogue.rs` has the fields (`Tell::Set`, `Tell::Json`, `Lies::Packs`, `Called`, `Needs`), `core/games/runner/src/ids.rs` reads and writes the entries. Missing: the runner's `mods.rs` side, `loader.rs`, the entries in `mods.json`, app, pages, docs, tests.

Everything below was read in documentation, guides or code. None of it was tried with a real game.

## A line in the game's config

| Game | File | Entry |
|---|---|---|
| Barotrauma | `config_player.xml`, `<regularpackages>` (may be `<regularpackages />`) | `<package path="LocalMods/<folder>/filelist.xml" />`, ordered; the server rewrites the file, so only while stopped |
| Black Mesa (likely) | `bms/addonlist.txt` | `"workshop\x.vpk" "1"` in `"AddonList"`, relative to `bms/addons` |
| Colony Survival | `gamedata/savegames/<world>/worldconfig.json`, `ModConfigEntries` | `{"ModName","ModVersionLastKnown":"---","Enabled":true}`; name from `gamedata/mods/<folder>/modInfo.json` `/0/name`; the world must exist |
| CryoFall (unsure) | `Data/ModsConfig.xml` | `<mod>id_version</mod>`, keep `core_…`; `.mpk` in `Data/Mods/`, id and version in its `Header.xml` |
| Foundry (unsure) | `Mods/modList.json` | `{"mods":[{"identifier","workshopFileId","enabled"}]}` |
| Luanti | none needed | mods in `.minetest/worlds/<world>/worldmods/` load by themselves |
| Bedrock | `worlds/<name>/world_behavior_packs.json`, `world_resource_packs.json` | `[{"pack_id":uuid,"version":[1,0,0]}]` from the manifest's header; packs in `behavior_packs/`, `resource_packs/`; `.mcpack` is a zip, `.mcaddon` a zip of several |
| Bannerlord | startup line | `_MODULES_*Native*Multiplayer*DedicatedCustomServerHelper*<name>*_MODULES_`, `Modules/<folder>/`; folder must be the Id in `SubModule.xml` |
| Onset | `server_config.json` `"packages"` | `packages/<name>/package.json`; sent to players |
| OpenTTD | `openttd.cfg` `[newgrf]` | `path.grf =` relative to `newgrf/`, spaces quoted, ordered, rewritten on exit; new games only |
| Palworld (Windows server) | `Mods/PalModSettings.ini` `[PalModSettings]` | `bGlobalEnableMod=True`, `WorkshopRootDir=…`, an `ActiveModList=<PackageName>` a mod, from `Mods/Workshop/<any>/Info.json` |
| PixARK (a report says it did not load) | `GameUserSettings.ini` `[ServerSettings]` | `ActiveMods=` |
| Wreckfest | `server_config.cfg` | `mods=a,b` (default `#mods=…`), folders in `mods/`; players need the same, in order |
| Stormworks (unsure) | `server_config.xml` | `<mods><path path=…/>` |

Not found: Stationeers' XML (needs BepInEx and LaunchPad), Wreckfest 2.

**Folder only:** custom HLDS maps, Teeworlds, Brickadia (`Saved/Worlds/<name>.brdb`), Sven Co-op, SuperTuxKart (`~/.local/share/supertuxkart/addons/{tracks,karts}/<id>/`), Post Scriptum (`PostScriptum/Plugins/Mods/<id>/`, maps in `PostScriptum/ServerConfig/MapRotation.cfg`), ATS and ETS2 (`server_packages.sii` and `.dat` beside `server_config.sii`), Tower Unite (`Tower/Condos/…`, `CondoFile=` in `TowerServer.ini`), Puck (`server_configuration.json`, `Plugins`), Rising World (`plugins/<name>/<name>.jar`).

**By id:** Holdfast (`mods_installed <id>` before the rotation, `load_mod <id>` in it), Killing Floor 2 (`LinuxServer-KFEngine.ini`: `[IpDrv.TcpNetDriver]` `DownloadManagers=OnlineSubsystemSteamworks.SteamWorkshopDownload` first, `[OnlineSubsystemSteamworks.KFWorkshopSteamworks]` `ServerSubscribedWorkshopItems=<id>`), Soulmask (`-mod="ID1,ID2"`), Modiverse (unsure), Myth of Empires (likely not by the server), Banana Shooter (`Servers/<server>/SteamWorkshopConfig.json`; its install needs a Steam account).

## Loaders

- **Counter-Strike 2:** Metamod 2.0 (alliedmodders/metamod-source, newest `2.0.0.*` prerelease) and CounterStrikeSharp (roflmuffin, `counterstrikesharp-with-runtime-linux-<v>.zip`) into `game/csgo/`; `Game csgo/addons/metamod` below `Game_LowViolence` in `game/csgo/gameinfo.gi` before every start; plugins in `game/csgo/addons/counterstrikesharp/plugins/<Name>/`.
- **Custom ReHLDS:** Metamod-R and AMX Mod X; `gamedll_linux "addons/metamod/metamod_i386.so"` in `liblist.gam`, `linux addons/amxmodx/dlls/amxmodx_mm_i386.so` in `addons/metamod/plugins.ini`, `.amxx` listed in `addons/amxmodx/configs/plugins.ini`.
- **Enshrouded:** EML, `dbghelp.dll` from Brabb3l/kfc-parser's latest release beside the exe, `WINEDLLOVERRIDES="dbghelp=native,builtin"`, `mods/<name>/mod.json`.
- **Uncertain:** Sons of the Forest (RedLoader), Astroneer (ModIntegrator).
- **Not:** Risk of Rain 2, Hurtworld (Oxide), Wurm (no licence), The Forest.

## Left out: an account, key or token

mod.io for Insurgency: Sandstorm and Pavlov VR, Counter-Strike 2's Workshop, search on CurseForge or the Steam Workshop. Mordhau's mod.io mods: unclear.
