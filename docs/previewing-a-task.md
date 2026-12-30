# How to preview a task's app

This guide shows how to try a task's change on a phone, before you read its diff. It assumes a
factory whose daemon runs under a systemd user manager on a machine of your tailnet, and a
repository whose app can serve on a port it is given. A task whose workflow has a `sandbox` gets no
preview. [previews.md](daemon/previews.md) explains what a preview may reach.

1. Write the command that starts your app in the factory folder, such as `scripts/preview`, and
   make it executable. It runs in the task's worktree and must listen on loopback, on `$PORT`:

   ```sh
   #!/bin/sh
   exec npm run dev -- --host 127.0.0.1 --port "$PORT"
   ```

2. Add a `[preview]` table to `factory.toml`, with the machine's tailnet address and a port that
   differs from `[serve] listen`'s:

   ```toml
   [preview]
   command = "scripts/preview"
   listen = "100.101.102.103:7350"
   ```

   Add `secrets = ["name"]` when the app needs a secret of `factory.toml`.

3. Run `priory check` on the factory folder, and fix what it reports.

4. Start the preview of task 12:

   ```sh
   priory preview 12
   ```

   Once the app answers on `$PORT`, it prints an address such as
   `http://100.101.102.103:7350/_priory/<secret>`. When the app stops first, or does not answer
   within 60 seconds, it prints why and exits 1.

5. Open that address on your phone. It signs the browser in and shows the app.

The preview stops after 15 minutes without a request, or when the task ends. To stop it sooner,
run `priory preview 12 --stop`. To get an address again, run `priory preview 12` again: the old
address stops working.

The app writes in the task's worktree, so read the run's next diff for files it left. Clear the
preview address's site data in your browser between tasks: every preview shares that one origin.
