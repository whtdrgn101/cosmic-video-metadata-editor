# Name of the application's binary.
name := 'video-metadata-editor'
# The unique ID of the application.
appid := 'io.github.whtdrgn101.cosmic-video-metadata-editor'

# Path to root file system, which defaults to `/`.
rootdir := ''
# The prefix for the `/usr` directory.
prefix := '/usr'
# The location of the cargo target directory.
cargo-target-dir := env('CARGO_TARGET_DIR', 'target')

# Application's appstream metadata
appdata := appid + '.metainfo.xml'
# Application's desktop entry
desktop := appid + '.desktop'
# Application's icon.
icon-svg := appid + '.svg'

# Install destinations
base-dir := absolute_path(clean(rootdir / prefix))
appdata-dst := base-dir / 'share' / 'metainfo' / appdata
bin-dst := base-dir / 'bin' / name
desktop-dst := base-dir / 'share' / 'applications' / desktop
icons-dst := base-dir / 'share' / 'icons' / 'hicolor'
icon-svg-dst := icons-dst / 'scalable' / 'apps'

# Default recipe which runs `just build-release`
default: build-release

# Runs `cargo clean`
clean:
    cargo clean

# Removes vendored dependencies
clean-vendor:
    rm -rf .cargo vendor vendor.tar

# `cargo clean` and removes vendored dependencies
clean-dist: clean clean-vendor

# Compiles with debug profile
build-debug *args:
    cargo build --locked {{args}}

# Compiles with release profile
build-release *args: (build-debug '--release' args)

# Compiles release profile with vendored dependencies
build-vendored *args: vendor-extract (build-release '--frozen --offline' args)

# Formats the source tree
fmt:
    cargo fmt --all

# Fails if any source file is not formatted
fmt-check:
    cargo fmt --all --check

# Runs a clippy check over the crate and its tests, failing on any warning.
# Lint levels live in Cargo.toml's [lints] tables so that `cargo check`, a
# plain build and rust-analyzer all apply exactly these rules too.
check *args:
    cargo clippy --all-targets --all-features --locked {{args}} -- -D warnings

# Runs a clippy check with JSON message format
check-json: (check '--message-format=json')

# Runs the unit tests
test *args:
    cargo test --locked {{args}}

# Measures test coverage and fails below the 90% line threshold
coverage *args:
    cargo llvm-cov --locked --summary-only --fail-under-lines 90 {{args}}

# Writes an HTML coverage report to target/llvm-cov/html
coverage-html *args:
    cargo llvm-cov --locked --html {{args}}
    @echo 'Report: target/llvm-cov/html/index.html'

# Lists the lines no test reaches
coverage-missing *args:
    cargo llvm-cov --locked --show-missing-lines {{args}}

# Audits dependencies for advisories, licenses, bans and sources
deny *args:
    cargo deny check {{args}}

# Every gate, in the order CI runs them. This is the definition of done.
lint: fmt-check check test coverage deny

# Run the application for testing purposes
run *args:
    env RUST_BACKTRACE=full cargo run --release --locked {{args}}

# Installs files
install:
    install -Dm0755 {{ cargo-target-dir / 'release' / name }} {{bin-dst}}
    install -Dm0644 {{ 'target' / 'xdgen' / 'app.desktop' }} {{desktop-dst}}
    install -Dm0644 {{ 'target' / 'xdgen' / 'app.metainfo.xml' }} {{appdata-dst}}
    install -Dm0644 {{ 'resources' / 'icons' / 'hicolor' / 'scalable' / 'apps' / 'icon.svg' }} {{ icon-svg-dst / icon-svg }}

# Uninstalls installed files
uninstall:
    rm {{bin-dst}} {{desktop-dst}} {{appdata-dst}} {{ icon-svg-dst / icon-svg }}

# Vendor dependencies locally
vendor:
    mkdir -p .cargo
    cargo vendor | head -n -1 > .cargo/config.toml
    echo 'directory = "vendor"' >> .cargo/config.toml
    tar pcf vendor.tar vendor
    rm -rf vendor

# Extracts vendored dependencies
vendor-extract:
    rm -rf vendor
    tar pxf vendor.tar

# Bump cargo version, create git commit, and create tag
tag version:
    find -type f -name Cargo.toml -exec sed -i '0,/^version/s/^version.*/version = "{{version}}"/' '{}' \; -exec git add '{}' \;
    cargo check
    cargo clean
    git add Cargo.lock
    git commit -m 'release: {{version}}'
    git commit --amend
    git tag -a {{version}} -m ''

# --- Flatpak packaging -------------------------------------------------------
# The manifest lives in `flatpak/` and is named after `appid`. Note that the
# Flatpak builds against org.freedesktop.Sdk.Extension.rust-stable, which is
# older than `rust-toolchain.toml`'s pin -- see the `rust-version` note in
# Cargo.toml before raising the MSRV, or these recipes stop building.
flatpak-manifest := 'flatpak' / appid + '.json'

# Every dependency has to be declared as a source because the Flatpak build runs
# with no network. Re-run this after any change to Cargo.lock, or the build will
# fail on a crate it cannot fetch. Needs `uv`; the script carries its own
# dependency metadata.
#
# Regenerates flatpak/cargo-sources.json from Cargo.lock
flatpak-sources:
    mkdir -p .flatpak/tools
    curl -sSL -o .flatpak/tools/flatpak-cargo-generator.py \
        https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/master/cargo/flatpak-cargo-generator.py
    uv run --script .flatpak/tools/flatpak-cargo-generator.py \
        Cargo.lock -o {{ 'flatpak' / 'cargo-sources.json' }}

# Builds and installs the Flatpak for the current user.
#
# This deliberately calls `flatpak-builder` rather than Flathub's `flathub-build`
# wrapper. That wrapper passes `--sandbox`, which refuses a `dir` source pointing
# outside the manifest's own directory -- so the `"path": ".."` that makes a
# local build read this checkout cannot work under it. The two are only
# reconcilable once the source becomes a `git` source pinned to a tag and a
# commit, which is what a Flathub submission uses anyway; at that point
# `flathub-build` is the right command and this recipe should go.
#
# The two exports are what the wrapper sets so that a builder running inside its
# own sandbox installs into the host's user installation.
#
# `--disable-rofiles-fuse` is needed for the same reason: rofiles-fuse is how
# flatpak-builder catches a build writing back into its own cache, and it cannot
# get a FUSE mount from inside the Builder flatpak once `--sandbox` is off. The
# cost is losing that check on a local build, not a different binary.
#
# The two screenshot flags are copied from `flathub-build` and are not optional:
# without them the compose step leaves the metainfo pointing at raw.github\
# usercontent.com, and the linter fails with `appstream-external-screenshot-url`
# and `appstream-screenshots-not-mirrored-in-ostree`. They make the build fetch
# each image and rewrite the URL to Flathub's own media host.
flatpak-build:
    flatpak run --command=bash org.flatpak.Builder -c '\
        export FLATPAK_BINARY=$(flatpak-spawn --host which flatpak); \
        export FLATPAK_USER_DIR="$HOME/.local/share/flatpak"; \
        exec flatpak-builder --force-clean --keep-build-dirs --user \
            --disable-rofiles-fuse --install-deps-from=flathub --ccache \
            --mirror-screenshots-url=https://dl.flathub.org/media \
            --compose-url-policy=full \
            --repo=repo --install builddir {{flatpak-manifest}}'

# Runs the installed Flatpak.
flatpak-run:
    flatpak run {{appid}}

# Checks the manifest and the appstream metadata the way Flathub does.
flatpak-lint:
    flatpak run --command=flatpak-builder-lint org.flatpak.Builder manifest {{flatpak-manifest}}
    flatpak run --command=flatpak-builder-lint org.flatpak.Builder appstream {{ 'target' / 'xdgen' / 'app.metainfo.xml' }}

# The two checks above run before a build. These run after one, against what
# `flatpak-build` actually produced, and are stricter: the composed appstream is
# where a missing screenshot is caught, which the pre-build `appstream` check
# cannot see. `flathub-build` fixes these directory names, so they are not
# configurable here.
#
# Checks the built artifacts the way Flathub does
flatpak-lint-built:
    flatpak run --command=flatpak-builder-lint org.flatpak.Builder builddir builddir
    flatpak run --command=flatpak-builder-lint org.flatpak.Builder repo repo

# Removes the installed Flatpak and flatpak-builder's working directories.
flatpak-clean:
    -flatpak uninstall -y --user {{appid}}
    rm -rf .flatpak-builder build repo
