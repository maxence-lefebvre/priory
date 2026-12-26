# How to install Priory

This guide shows how to install `priory`: the release binary with `install.sh`, a build with Nix,
or a build from a clone.

## Before you start

- Linux on x86_64 or aarch64, or macOS on Apple silicon. Each release builds the macOS binary and
  checks that it installs and prints its version. The test suite runs on Linux only.
- For the install script: `curl`. To verify the build's origin, [gh](https://cli.github.com/)
  2.49 or later, signed in.
- For the Nix build: Nix with flakes.
- For a build from a clone: `git` and the Rust toolchain. `rust-toolchain.toml` pins the version,
  and `rustup` installs it on the first build.

## 1. Install the binary

### With the install script

`install.sh` installs the binary of the latest
[release](https://github.com/maxence-lefebvre/priory/releases) to `~/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/maxence-lefebvre/priory/main/install.sh | sh
~/.local/bin/priory --version
```

The script does not change your `PATH`. When `~/.local/bin` is not on it, the script says so: add
it in your shell's profile, such as `~/.bashrc`, to run `priory` by name, then open a new terminal:

```sh
export PATH="$HOME/.local/bin:$PATH"
```

#### What the script checks

The script takes the binary for Linux x86_64, Linux aarch64 or macOS on Apple silicon, and checks
it against its `.sha256`. The `.sha256` sits beside the binary in the same release, so it only
catches a broken download. When [gh](https://cli.github.com/) is on your `PATH` and signed in, the
script also runs `gh attestation verify`, which proves this repository's release workflow built the
binary, and refuses a binary it cannot verify. Without gh, or with a gh older than 2.49, which has
no `attestation` command, it prints a note and skips that check.
Run `sh install.sh --prefix /usr/local` from a clone to install to `/usr/local/bin`. Set
`PRIORY_RELEASE_URL` to a release's download address to pick a release other than the latest. With
[cargo-binstall](https://github.com/cargo-bins/cargo-binstall),
`cargo binstall --git https://github.com/maxence-lefebvre/priory priory` downloads the same binary.

### With Nix

The repository is a Nix flake. Its default package builds `priory` from source with nixpkgs' Rust
toolchain, so the first install compiles it. The flake also holds a development
shell, `nix develop`, with the tools the tests need.

Run `priory` once without installing it:

```sh
nix run github:maxence-lefebvre/priory -- --version
```

Install it to your Nix profile:

```sh
nix profile install github:maxence-lefebvre/priory
```

To pin a version, add a commit to the reference, such as
`github:maxence-lefebvre/priory/<commit>`. The v0.1.0 tag holds no flake.

To add Priory to your own flake, such as a NixOS or home-manager configuration, take it as an
input and use its package or its overlay:

```nix
{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
  inputs.priory.url = "github:maxence-lefebvre/priory";

  outputs = { nixpkgs, priory, ... }: {
    nixosConfigurations.my-machine = nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      modules = [
        ({ pkgs, ... }: {
          nixpkgs.overlays = [ priory.overlays.default ];
          environment.systemPackages = [ pkgs.priory ];
        })
      ];
    };
  };
}
```

### From a clone

Build Priory from a clone of this repository:

```sh
git clone https://github.com/maxence-lefebvre/priory
cd priory
cargo install --path crates/priory
```

`cargo install` builds Priory and puts `priory` in `~/.cargo/bin`, which `rustup` added to your
`PATH`, so every terminal you open finds it.

## 2. Check the version

Run `priory --version`, or `~/.local/bin/priory --version` before `~/.local/bin` is on your `PATH`.
It prints the version you installed.

## What a release holds

Each release also holds `priory-herdr.tar.gz`, the [Herdr commands](adapters/herdr.md) `attach` and `deliver`,
`priory-github-extension.zip`, the [GitHub extension](adapters/github.md), and
`priory-claude-plugin.tar.gz`, the [Claude Code plugin](adapters/claude-plugin.md).
Each of these three archives holds the repository's `LICENSE`: in the `herdr/` and `claude-plugin/`
folders, and at the root of the extension's zip.

The release binaries leave out the cargo features. A build from source can add them: the
in-process embedding model for search with `--features model`, and the Postgres event log, which
lets several machines share one log, with `--features postgres` (see
[`[log]`](reference/factory.md#log)).

The Nix flake builds the default cargo features only, like the release binaries. To run Priory as
services, see [How to run Priory as services](running-as-services.md) and point `ExecStart` at the
`priory` of your profile.
