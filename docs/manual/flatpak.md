# Kelvin on Linux with Flatpak

To open an existing design, choose **Open Project** and select its folder. The file picker grants Kelvin access to the folder you choose. Selecting only the project file can leave the board, schematic and libraries out of reach. If Kelvin asks for the folder, choose the folder that contains the project file.

Choose a shared folder when you create a project or save an export for another program. Files in Kelvin’s private home directory stay inside the sandbox. Host programs and credentials may also be unavailable there.

## Build and install a local bundle

On x86-64 Linux, install Flatpak, flatpak-builder, Git, curl and Python 3 with aiohttp, tomlkit and PyYAML. Allow about 25 GB for the build. Run these commands from the repository root.

```sh
work="$HOME/kelvin-flatpak"
tools/release/flatpak.sh "$work"
flatpak install --user --bundle "$work/Kelvin-linux-x86_64.flatpak"
flatpak run dev.kelvin.Kelvin
```

The script builds the current Git commit. Commit local changes first if you want them in the bundle. It adds Flathub for the current user to fetch the Freedesktop runtime and SDK. The script prints the source commit and the SHA-256 digest of the local bundle. It publishes nothing.

Install a newer bundle to update a local build. Kelvin disables its built-in updater in the sandbox. To run the command line or start an MCP server, use the packaged executable.

```sh
flatpak run --command=kelvin dev.kelvin.Kelvin version
flatpak run --command=kelvin dev.kelvin.Kelvin mcp
```

Configure the server in your agent on the host. The server has the same file access as the app.
