# How to set up the Herdr commands

This guide shows how to name Priory's two Herdr commands in a factory: `attach`, which opens a
step's runs in a kept hc terminal, and `deliver`, which brings an outside ask's answer back to the
Claude session that asked. It also shows how to remove what the former Herdr panels installer
left. [How the Herdr commands work](adapters/herdr.md) explains what each command does.

## Before you start

- `hc` and Python 3 on the machine that runs the daemon, with `hc` on the daemon's `PATH`.
- A clone of this repository, or the `priory-herdr.tar.gz` of a release, which holds
  `herdr/attach` and `herdr/deliver`.
- If this machine has panels or layouts from an earlier release, follow
  [Remove an earlier install](#remove-an-earlier-install) first.

## 1. Put the commands in the factory folder

From the factory folder, copy `adapters/herdr/`, or link it:

```sh
mkdir -p adapters && ln -s ~/src/priory/adapters/herdr adapters/herdr
```

## 2. Open runs in Herdr when they start

This step is optional.

1. Add the command to `factory.toml`:

   ```toml
   [runs]
   attach = "adapters/herdr/attach"
   ```

2. Set `attach = true` on each model step whose runs should open.
3. Set `PRIORY_HERDR_SPACE` to the id of the Herdr space that shows runs, in the daemon's
   environment. `hc get $HC_TERMINAL_ID` in a terminal of that space prints its `herdr.space`
   label.
4. Restart the daemon, and run `priory check`.

The next run of a flagged step opens a kept hc terminal in a tab named `task-<task>` of that space.
The terminal runs the tmux command that `priory attach <task> --read-only --follow --print` prints.
[Opening runs in Herdr](adapters/herdr.md#opening-runs-in-herdr) says what the script does and how
it fails.

## 3. Deliver answers to the session that asked

This step is optional.

1. Add the command to `factory.toml`:

   ```toml
   [asks]
   deliver = "adapters/herdr/deliver"
   ```

2. Restart the daemon, and run `priory check`.

An answer to an ask that `priory ask` sent from an hc terminal now reaches that terminal's Claude
session. [Delivering answers](adapters/herdr.md#delivering-answers) says how it finds the session
and when it gives up.

## Remove an earlier install

Earlier releases shipped Herdr panels and an `install` script that linked or copied them into
Herdr's folder and wrote layouts there. Priory no longer ships them: the web view does their job,
and keeping 12 mods in step with each web view and endpoint change cost more than they gave. Herdr
still opens runs through `attach` and `deliver`. Herdr's folder is `$HERDR_APP_HOME`, or `~/.config/herdr-app`. On each machine whose Herdr
had the panels:

1. List what the installer made:

   ```sh
   app="${HERDR_APP_HOME:-$HOME/.config/herdr-app}"
   ls -ld "$app"/mods/priory-* "$app"/layouts/priory.json "$app"/layouts/priory-*.json
   ```

2. Remove each `mods/priory-*` entry that is a link into a Priory checkout, or a folder that holds
   `.priory-installed`. A folder without that file is not the installer's: check it before you
   remove it.
3. Remove `layouts/priory.json` and each `layouts/priory-NAME.json` whose root `id` starts with
   `priory-generated`:

   ```sh
   grep -l '"id": "priory-generated' "$app"/layouts/priory*.json
   ```

4. Remove `$app/.priory-staging` if it exists.
5. Remove the `priory` object from Herdr's `settings.json`, and any `keys.json` binding to the
   `priory` layout.
6. Restart Herdr. Its layout picker no longer offers `priory`.
