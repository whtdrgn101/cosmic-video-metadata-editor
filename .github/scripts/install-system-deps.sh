#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
#
# Install the system libraries libcosmic links against, on a GitHub-hosted
# Ubuntu runner.
#
# Why this is a script rather than two lines of apt-get in the workflow: on
# 2026-12-10 a runner VM came up with no Ubuntu archive in its apt sources at
# all. `apt-get update` fetched only packages.microsoft.com, exited 0, and the
# install then failed with "Unable to locate package clang" for every package
# including ones that have been in main for a decade. The run before it, on
# the same workflow 35 minutes earlier, fetched the mirrorlist and
# azure.archive.ubuntu.com normally.
#
# Two things about that are worth engineering around. `apt-get update`
# succeeding on an index that holds no Ubuntu packages means a broken image
# reads as a missing dependency, which is the most misleading failure a CI log
# can offer. And a retry of `apt-get update` cannot fix it, because what is
# missing is the sources file it reads.
#
# So this script does three things the one-liner could not:
#
#   * retries `apt-get update`, which handles the ordinary transient failure
#     of a mirror returning errors for a few seconds;
#   * checks that every package has a candidate version *before* installing,
#     which is the only reliable way to tell an empty index from a typo;
#   * restores an Ubuntu archive source and tries again when it does not,
#     falling back to a second mirror in case the first is what is broken.
#
# Everything it writes goes to an ephemeral runner VM. Do not run it on a
# machine whose apt configuration you care about.
set -euo pipefail

# libcosmic links against Wayland, xkbcommon and libdrm, and drm-sys generates
# its bindings with bindgen, which needs clang.
packages=(clang libdrm-dev libwayland-dev libxkbcommon-dev pkg-config)

# Tried in order: the runner's local mirror first, since it is what a healthy
# image uses and is far the fastest, then the canonical archive for when the
# mirror itself is the problem.
mirrors=(http://azure.archive.ubuntu.com/ubuntu http://archive.ubuntu.com/ubuntu)

# apt needs the archive's signing key to trust what it downloads. An image
# missing this is broken beyond what a sources file can repair, and installing
# unverified packages is not an acceptable way to keep the build green.
keyring=/usr/share/keyrings/ubuntu-archive-keyring.gpg

# A mirror answering with errors for a few seconds is the common transient
# failure and clears on its own, so three attempts with a pause between them.
update_with_retries() {
  local attempt
  for attempt in 1 2 3; do
    if sudo apt-get update; then
      return 0
    fi
    echo "::warning::apt-get update failed (attempt ${attempt} of 3); retrying" >&2
    sleep 5
  done
  return 1
}

# True only when every wanted package has a real candidate version, which is
# what an index holding the Ubuntu archive gives us. An unknown package prints
# nothing and one with no installable version prints "(none)"; both mean the
# install ahead would fail.
all_packages_available() {
  local package candidate
  for package in "${packages[@]}"; do
    candidate="$(apt-cache policy "${package}" 2>/dev/null |
      sed -n 's/^[[:space:]]*Candidate:[[:space:]]*//p')"
    if [[ -z "${candidate}" || "${candidate}" == "(none)" ]]; then
      echo "No candidate version for ${package}" >&2
      return 1
    fi
  done
  return 0
}

# Write a deb822 source for one mirror, which is the format Ubuntu 26.04 uses.
# The codename is read from the running image rather than hard-coded so that
# the next time ubuntu-latest moves, this keeps working instead of pinning the
# repair to a release that is no longer installed.
restore_sources() {
  local uri="$1" codename
  codename="$(. /etc/os-release && echo "${VERSION_CODENAME}")"
  if [[ -z "${codename}" ]]; then
    echo "::error::/etc/os-release carries no VERSION_CODENAME" >&2
    return 1
  fi
  echo "::warning::Ubuntu archive missing from apt sources; restoring ${uri} for ${codename}" >&2
  sudo tee /etc/apt/sources.list.d/ubuntu.sources >/dev/null <<EOF
Types: deb
URIs: ${uri}
Suites: ${codename} ${codename}-updates ${codename}-security
Components: main universe restricted multiverse
Signed-By: ${keyring}
EOF
}

install_packages() {
  sudo apt-get install --no-install-recommends -y "${packages[@]}"
}

# The happy path, and the one a healthy runner always takes: update, confirm,
# install. A failed update is not fatal on its own, because the repair below
# may be exactly what it needs.
update_with_retries || true

if all_packages_available; then
  install_packages
  exit 0
fi

if [[ ! -f "${keyring}" ]]; then
  echo "::error::${keyring} is missing, so the Ubuntu archive cannot be trusted." >&2
  echo "This is a broken runner image, not a problem with this repository." >&2
  exit 1
fi

for mirror in "${mirrors[@]}"; do
  restore_sources "${mirror}"
  update_with_retries || continue
  if all_packages_available; then
    install_packages
    exit 0
  fi
done

echo "::error::No apt mirror could supply ${packages[*]}." >&2
echo "The runner image came up without a usable Ubuntu archive; re-run the job." >&2
exit 1
