# Name of the application's binary.
name := 'video-metadata-editor'
# The unique ID of the application.
appid := 'io.github.whtdrgn101.VideoMetadataEditor'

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

