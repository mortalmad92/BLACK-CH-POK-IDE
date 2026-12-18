# Cross-platform Rust main menu — experimental

Rust/egui (eframe 0.33.3, OpenGL) renders the header's standard dropdown
menus in a separate native window. Windows, Linux (X11/Wayland) and macOS
share one source. Python still owns all existing callbacks, permissions,
state, editor, dialogs, specialized model/workspace selectors and the main
Tk window. No command is reconstructed from a label or executed in Rust.

The host sends a bounded UTF-8 snapshot over stdin and receives a single
numeric selection or CANCEL on stdout. No network listener, shell command,
model data or credentials are required. A new menu or owner click cancels
the old session; selection is checked against that same snapshot. The
candidate is opt-in and hash-pinned; failure falls back to the existing
menu. Search, keyboard navigation, scroll, dark/light and Cyrillic labels
are supported. Window placement is OS-managed during this candidate phase.

This independent workspace does not change root Cargo.lock or the offline
Point Edit build. eframe is pinned (MIT OR Apache-2.0); review its exact
transitive lock, bundled font notices, dependency metadata and licenses
before distributing. CI generates a candidate lock only when absent and
builds offline after fetching it. Commit the reviewed lock before release.
The initial CI compiles and tests all three OSes; Linux also opens a real
window under Xvfb. Physical Windows/macOS/Wayland testing remains required.

To try a locally reviewed, built binary, set both environment variables:

    BLACKCHPOK_RUST_MENU=/absolute/path/to/blackchpok-menu
    BLACKCHPOK_RUST_MENU_SHA256=<trusted SHA-256>

On Windows the filename is blackchpok-menu.exe. Start the existing IDE
normally with these variables. Unset both to restore the default Tk menu.
Do not run a candidate that has not passed dependency/security review.

English is the primary/default UI language; Ukrainian is a full secondary locale. BCMENU2 carries the selected locale explicitly. Older candidate binaries reject this version and the host falls back to the existing menu. Linux X11 smoke includes libxkbcommon-x11-dev.
