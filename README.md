# COSMIC PhotoLab

Import photos from a USB camera and print JPEG or PNG files through CUPS. COSMIC PhotoLab runs as a standalone Wayland application or a COSMIC panel applet.

The welcome screen offers **Import Photos** and **Print Photos**. Use **Home** to switch between them without losing your settings or print batch. You can print files already on your computer without connecting a camera.

## Install and launch

For a native build, install Rust 1.93 or newer, Make, pkg-config, the xkbcommon development files and the CUPS 2 client library (`libcups.so.2`). Camera import uses the `gphoto2` command. The file chooser needs a working desktop portal.

From the project directory, run the following command to install under `~/.local`.

```sh
make install
```

Open **Fuzzel** or your desktop launcher and select **COSMIC PhotoLab**. The launcher opens the standalone window. You can also run `~/.local/bin/cosmic-photolab` directly.

On COSMIC, add **COSMIC PhotoLab** from **Settings → Desktop → Panel → Applets**. The panel uses a separate hidden desktop entry that runs `cosmic-photolab --applet`.

For a system install, run `make build` followed by `sudo make install PREFIX=/usr/local`. To remove a native installation, use `make uninstall` with the same prefix and permissions.

For Flatpak builds, see the [packaging guide](packaging/README.md). The new ID is `io.github.alesvomacka.CosmicPhotoLab`. The older Camera Import Applet is a separate installation and can remain installed during migration.

## Import photos

1. Connect and turn on the camera, then choose **Import Photos**. Select the camera and a destination folder.
2. Keep **Import new only** enabled to skip existing paths. Optionally create a subfolder named for the local export date or preserve the camera folder structure.
3. Choose **Import**. Follow progress or cancel after the current camera operation. Originals stay on the camera.

Import supports the files exposed by gphoto2, including RAW images, JPEGs, videos and sidecars. To print a RAW photo, first export it as a JPEG or PNG.

## Print photos

Configure the printer as a CUPS queue on the host. The paper presets match the Canon SELPHY CP1500. Other drivers may use different media names.

| Section | Controls |
| --- | --- |
| Printer and photos | Select a queue, add files, choose paper and arrange photos on the sheet. |
| Preview | Review the current sheet. Use the page arrows beside **Rotate sheet** to check the batch. |
| Photo adjustments | Adjust exposure from −3 to +3 EV, adjust contrast from −100% to +100%, or enable black and white. Changes apply to the entire batch and leave originals untouched. |
| Print | Set 1–20 copies of the batch and check the total sheet count before printing. |

**Paper and layout.** The default is landscape postcard paper (100 × 148 mm). L (89 × 119 mm) and card (54 × 86 mm) are also available. Choose 1, 2, 4, 6 or 9 photos per page. **Rotate sheet** switches the whole batch between portrait and landscape. Grid dimensions show columns × rows.

**Margins and cropping.** The slider sets equal margins on all four sheet edges and equal gaps between frames. Photos rotate to match their frames. Leave **Crop to fill** off to keep the entire image. For edge-to-edge output, enable **Borderless** and **Crop to fill** and set margins to zero. Actual edge trimming depends on the printer.

**Dark prints.** Increase **Print gamma** to lighten shadows and midtones on paper without changing the preview. Queues whose names contain both SELPHY and CP1500 start at 1.50. Gamma preserves color proportions and automatically adds midtone contrast (+20% at 1.50). Use **Contrast** under **Photo adjustments** for further adjustments to both preview and print. Other queues start at 1.00. Choose **Neutral** for uncorrected output. PhotoLab remembers adjustments per queue until you close the app. Try one sheet first, especially if you previously increased exposure to compensate.

**Print jobs.** PhotoLab renders a temporary 300 dpi PDF, submits the batch as one CUPS job and removes the temporary file. Track or cancel queued jobs in the system print manager.

## Development

```sh
cargo run --locked
make check
```

The check target runs formatting checks, Rust tests, Clippy and Python camera integration tests. The project is based on the [COSMIC applet template](https://github.com/pop-os/cosmic-applet-template) and licensed under [MPL 2.0](LICENSE).
