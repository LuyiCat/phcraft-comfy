# photocraft-ios

PhotoComfy for iOS and iPadOS: the same `ui-egui` shell and engine as the desktop, run by eframe's
native runner on Metal. A plain Rust `[[bin]]` — winit's iOS backend calls `UIApplicationMain`
itself from `EventLoop::run_app`, so no Objective-C bootstrap and no exported symbols are
needed; the binary is the app bundle's `CFBundleExecutable`.

Touch input is egui input: winit's iOS backend delivers taps (and Apple Pencil force, as
`Force::Calibrated`) as egui `Touch`/pointer events, `input/stylus.rs` feeds the pressure, and
`touch_twins` de-duplicates double-delivered taps in `raw_input_hook`. Two fingers pan and pinch
the canvas (Photoshop on iPad); one finger draws nothing — see Drawing input below. The interface
runs in Preferences ›
Interface › Touch Interface (on by default on iPadOS): magnified targets, always-visible scroll
bars, and the safe area respected at the screen edges. Services the OS doesn't provide an iPad
app (desktop file dialogs, the clipboard bridge, crash recovery) stay unset and the shell
degrades gracefully, as in the browser; preferences persist in the app container's
`Application Support/PhotoComfy` directory.

## Drawing input

Who may draw, fill and select is iOS's one decision (`src/drawing.rs`, agent.md §1.3), taken from
the device idiom UIKit reports — never from the screen's size:

- **iPad**: the Apple Pencil alone drives every drawing tool — the brush family and erasers,
  retouching, the fills, the selection tools, the Pen and shape tools, the Type Masks — and the
  painting gestures of the workspaces (Liquify, Content-Aware Fill, Select and Mask, Vanishing
  Point). A finger never does: the canvas refuses its press with “Painting needs the Apple Pencil”
  and keeps the finger for the interface and for navigation (two fingers pan and pinch, a held
  finger opens the context menu). Moving, cropping, sampling and the Type tools stay every
  pointer's. A mouse, a trackpad and automation draw as before.
- **iPhone**: nobody draws. The toolbar shows no drawing tool, no tool command selects one, the
  Select menu, Edit › Fill, Stroke and Content-Aware Fill and Layer › New Fill Layer are
  greyed out, and the canvas
  refuses every such gesture with “Drawing, filling and selecting are not available on this
  device”.
- **Android** makes no such decision: its shell keeps the shared default, any input.

The shared crate holds only the platform-neutral gate (`crates/ui-egui/src/input/draw_policy.rs`,
set with `PhotocraftApp::set_draw_policy`); there is no platform test in the drawing logic itself.
On the iPad the pencil also owns the pointer (`PencilPointer`): egui-winit emulates it from the
first touch that starts, so a finger holding it — the resting hand — would keep the pencil from a
stroke. The shell ends a finger's canvas press when the pencil lands, writes the pencil's pointer
events itself while egui-winit writes none, and a finger joining mid-stroke stands nothing down.
The pencil holds no context menu (`long_press.rs`), and a canvas press iPadOS cancels is released.

## Fonts

iPadOS, unlike macOS, lets no app read the system font files, so the UI's script fallback needs
the embedded craft-fonts faces: `ios/build.sh` picks up the project-root checkout
(`craft-fonts/`) automatically, exactly like a desktop build with `CRAFT_FONTS_DIR`. Mobile builds
require it and stop with an error if it is absent, rather than shipping missing glyphs. The system locale (for the
interface language and the CJK script choice) is read from `NSLocale` at startup.

The Type tool also offers the PhotoComfy font pack ([docs/photocomfy-fonts.md](../../docs/photocomfy-fonts.md)):
19 Chinese families — Noto Sans and Serif in the Simplified and Traditional sets, LXGW WenKai Lite, Smiley Sans,
Zhuque Fangsong, Yozai, the ZCOOL faces and the handwriting faces — that `ios/build.sh` embeds after the craft
fonts. The pack is not in git: the first build that needs it runs `scripts/photocomfy-fonts.sh` (about 190 MB of
downloads into the ignored `photocomfy-fonts/`, checked against `scripts/photocomfy-fonts.lock`), then sets
`PHOTOCOMFY_FONTS_DIR`. The licence texts of every embedded font ship inside the bundle as `Licences/`.
Under a Chinese interface the font menu heads its list with a 中文字体 group that names these families in
Chinese and shows a Chinese sample beside each, so they read as Chinese fonts rather than as more Latin ones.

## Font import

The Type tool's font menu folder button imports `.ttf`, `.otf`, `.ttc` and `.otc` files from
Files, iCloud Drive and other document providers. Every family in the picked file joins the font
list and the first is selected for the current text or the next text layer. Valid files are copied
to `Application Support/PhotoComfy/Fonts` under a content-derived name and registered again at
launch; malformed font data is rejected without saving a copy. The menu entry is available on the
native shells with a persistent font directory and hidden on the web.

## Brush import

Brush Settings › Brushes › the folder button imports Photoshop brush libraries (`.abr`), Procreate brushes
(`.brushset` sets and single `.brush` files) and images (a tip, as Define Brush Preset makes one). Each file
becomes a preset group named after it, with its first brush current. `PCDocumentPicker.m` opens the system
picker on `public.data`, so every file shows whatever its extension and `.brushset` files are picked straight
from Files (Downloads, iCloud Drive); the picked bytes are routed by extension in
`crates/ui-egui/src/preset_files_ui.rs`, so no path is read. What a Procreate brush keeps outside the file
(Procreate's own shape and grain images) or what this brush model has no equivalent for is replaced and
reported: [docs/photocomfy-brushes.md](../../docs/photocomfy-brushes.md).

## Build and run

Use **Xcode only** for iOS builds, signing, installation, simulation and device runs. Open
`ios/PhotoComfy.xcodeproj`, select the PhotoComfy scheme and an iOS/iPadOS Device (or a connected
iPhone/iPad), then press **Run**. Do not invoke `ios/build.sh`, Cargo iOS targets, `xcodebuild`,
`xcrun`, `simctl`, standalone Simulator or another IDE directly. If the simulated device window
is not visible, open Xcode's DeviceHub.

The target's Xcode script phase internally runs `ios/build.sh` as part of the Xcode build and
Xcode signs the bundle. The phase is marked to run on every build (`alwaysOutOfDate`): Cargo decides
what to rebuild from the whole workspace, which `inputPaths` cannot list, and a skipped phase left the
bundle with Xcode's empty binary in place of the Rust one after an edit to a shared crate. Both Xcode Debug and Release builds include the Image API integration
and HEIC/HEIF import. The Release archive therefore carries the same editing and generation
features. For a build that deliberately omits the Image API transport, set
`PHOTOCOMFY_DISABLE_AIGC=YES` in the Xcode build settings or scheme. Such a build names no
generation entry either: the shell calls `PhotocraftApp::set_generation_removed()`
(`crates/ui-egui/src/generation.rs`), so the drawer's Generate button and the File and Window
menu items are gone and their command ids are refused. For a real iPad with a free
Apple ID, set the target's Signing & Capabilities team to your Personal Team, connect the iPad,
and press Run. The free profile expires after 7 days — press Run again to re-sign.

## Sideload to a real iPad with a free Apple ID (no App Store review)

1. Connect the iPad and open `ios/PhotoComfy.xcodeproj` in Xcode.
2. Select the PhotoComfy target › Signing & Capabilities › check "Automatically manage
   signing" and pick your **Personal Team** (sign in with your free Apple ID under Xcode ›
   Settings › Accounts if prompted).
3. On the iPad, trust the developer: Settings › General › VPN & Device Management › your
   Apple ID › Trust (first run only).
4. Select your iPad as the run destination and press Run. Xcode builds through
   `ios/build.sh`, signs, and installs.
5. The free profile expires after **7 days**: run again from Xcode to re-sign (data is kept).
   A free account signs at most 3 apps at once. A paid Apple Developer Program membership
   ($99/year) lifts the expiry to a year and adds TestFlight, but is not needed for personal
   use.

## Opening and saving files

File ▸ Open presents the system document picker (`ios/PCDocumentPicker.m`, driven from safe
Rust through the C ABI in `src/picker.rs`; the picker reads the files — security scope and
all — inside its delegate and hands `(name, bytes)` to the shell, which answers the app's
pending dialog with the contents). File ▸ Save writes the document's real file in the app's
Documents folder (Files › On My iPad › PhotoComfy), so it saves back in place and appears in
Open Recent. File ▸ Save As first presents the system file picker for a destination; the
delegate returns that real path, the normal save flow writes it, and the picker grant is
kept for later saves. Folder pickers are not offered (as on the web). `src/picker.rs` holds
this crate's only unsafe: the pointer reads that copy the callback's bytes across the ABI.

Apple Pencil pressure/tilt arrives through winit's iOS touch events and the stylus feed, like
a pen on the desktop.

## Troubleshooting

- **Nothing appears when you Run (Xcode 26+)**: this Xcode has no Simulator.app — simulator
  windows live in **DeviceHub** (`Xcode ▸ Open Developer Tool ▸ DeviceHub`, or it opens on
  Run). If the device shows "Not running" there, double-click its row to open its window and
  check whether the app is already running.
- **Xcode says "Unable to launch … No such process" on Run**: the app is fine — the debugger
  attaching to this ~127 MB binary on a simulator times out and Xcode reports the launch as
  failed while the process comes up moments later (the launch trail in `Documents/launch.log`
  completes and the UI renders). The shared scheme already runs without a debugger attached
  (`selectedDebuggerIdentifier` empty in `PhotoComfy.xcscheme`), which keeps Run from reporting
  this at all. If you ever see it anyway, inspect the Device in Xcode's DeviceHub — the app is there.
- **UIScene adoption (iPadOS 26+/27)**: iOS 27 traps at launch for apps that don't adopt the
  UIScene lifecycle (`EXC_BREAKPOINT` in
  `UIApplicationEvaluateRuntimeIssueForNoSceneLifecycleAdoption`; iOS 26 only warns). The app
  adopts it without touching the winit fork or writing unsafe Rust: `build.rs` compiles an
  empty ObjC scene delegate (`ios/PCSceneDelegate.m`, force-loaded past the Apple linker's
  dead-strip of unreferenced members) into the binary, and Info.plist's
  `UIApplicationSceneManifest` names it (`UISceneDelegateClassName`). winit keeps driving the
  window through the classic path — its plain UIWindow attaches to the foreground scene the
  manifest creates. The delegate class name is the load-bearing part: a manifest without one
  leaves no foreground scene and every OS shows a black screen.
- **Relaunch rendered blank (first launch after install fine)**: fixed — once Info.plist
  adopts scenes, UIKit saves the scene session to `Library/Saved Application State` and
  restores it on the next launch, and the restored scene never attaches winit's freshly
  created window (egui's viewport stays its 10000x10000 default). The shell now drops its own
  saved scene state before the UI starts (`discard_saved_scene_state` in `src/main.rs`), so
  every launch takes the fresh-install path. Verified: four consecutive relaunches on the
  iOS 27.2 simulator render identically; iOS 27.0 and Xcode device runs likewise.
- **Blank screen for a while, then the app appears**: that is the cold start, not a fault — a
  freshly booted simulator's first launch takes ~13 s from launch to first frame (loading the
  ~127 MB binary and compiling the GPU pipelines); every later launch is ~1 s. The launch
  screen is dark to match the app, so it reads as loading rather than a white screen. Wait out
  the first launch after booting a simulator or a device restart.
- **Opens to a white screen on the device and quits at once**: usually the expired signing
  profile — a free profile lasts 7 days, and an expired app is killed the moment it launches.
  Run again from Xcode to re-sign; check Settings › General › VPN & Device Management.
- **Chinese in a canvas text layer** (development builds only; App Store builds leave these out):
  `PHOTOCRAFT_TYPE_PROBE=1` starts a Type edit and replays a pinyin keyboard session through the
  text input view — marked text, commits, backspaces — and `Documents/launch.log` names the layer
  text after every step (it ends at 中文字体书). `PHOTOCRAFT_FONT_SPECIMEN=1` writes one line of
  Chinese per embedded CJK family, so a screenshot shows every bundled face drawing.
- **A finger draws, or the pencil does not** (development builds only): `PHOTOCRAFT_DRAW_PROBE=1`
  replays finger and pencil touches on the canvas exactly as egui-winit delivers them — a finger
  drag, a pencil drag, a finger holding the pointer when the pencil lands, the resting hand
  joining a stroke, a marquee and a fill — and `Documents/launch.log` says after each what it
  committed and whether that is what the device's policy expects. Every line should end in “as
  expected”: a finger commits nothing on the iPad, the pencil's strokes survive the hand, and on
  the iPhone nothing commits at all.
- **Anything else**: the build writes a startup trail to `Documents/launch.log`
  (`launched / app created / first frame` — the missing step names where it stopped) and every
  Rust panic with a backtrace to `Documents/crash.log`, both readable over Finder file sharing
  or Files › On My iPad › PhotoComfy. Send them and the step names the failure.
