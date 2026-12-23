# PatchBukkit

A plugin for [PumpkinMC](https://pumpkinmc.org/) that adds support for [PaperMC](https://papermc.io/), [Spigot](https://www.spigotmc.org/), and [Bukkit](https://dev.bukkit.org/) plugins.

## Installation

1. **Requirement**: Install Java 25 or newer.
2. **Download**: Grab the library matching your operating system from the Releases page:
3. **Deploy**: Place the downloaded file into your PumpkinMC `plugins/` directory. (Run PumpkinMC once to generate this folder if it doesn't exist).
4. **Initialize**: Restart PumpkinMC. This creates the `plugins/data/patchbukkit/` directory.
5. **Add Plugins**: Drop your .jar plugin files (Paper/Spigot/Bukkit) into the newly created `plugins/data/patchbukkit/patchbukkit-plugins/` folder and restart.

## Development

If you wish to contribute to PatchBukkit, follow the following steps:

1. Clone [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin) next to this repository, into a folder named `Pumpkin`. The build reads its plugin API definitions from there.
2. Run `./build.sh`
3. Copy the generated native library from `rust/target/debug/` (or `rust/target/release/`) to your PumpkinMC `plugins/` directory.
4. Start Pumpkin once to create the `plugins/data/patchbukkit/` directory, then place your `.jar` plugins in `plugins/data/patchbukkit/patchbukkit-plugins/`.

There is also an [architecture guide](https://github.com/Pumpkin-MC/PatchBukkit/blob/master/ARCHITECTURE.md) available.
