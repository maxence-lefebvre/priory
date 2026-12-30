# Evidence a reviewer can watch

This page explains how a run attaches screenshots, recordings or a live preview to its result, so a
person sees the change work before reading the diff. It holds the slices still to build and the
open questions they need.

Status: partly built. The first slice is built: a step's `record` command, `priory evidence`, the
`attachments` API and the Evidence section of the pull request body, as
[evidence.md](../daemon/evidence.md) describes. Later slice 4, before and after, is built, and
later slice 2, the preview, is built for the command line. The task page does not draw the items
yet: the review page shows the screenshots.

Minutes of a person's attention per merged pull request is Priory's first [success
measure](../prd.md#success-measures). Evidence must never hold a secret. Code can enforce that for
text. For pixels it can only narrow where a secret could come from.

## The model

### An evidence item

Built: [evidence.md](../daemon/evidence.md#an-evidence-item) describes it. The change running for
a person to try is no item but a [preview](../daemon/previews.md), later slice 2.

### Who may make an item

Built: [evidence.md](../daemon/evidence.md#a-steps-record-command) and
[evidence.md](../daemon/evidence.md#a-cast-the-agent-adds) describe the two doors. An agent cannot
add an image or a video: see open question 2.

### Never secrets

Built: [evidence.md](../daemon/evidence.md#never-secrets) describes the checks. The later slices
rely on one rule of it: bytes leave the machine only under a person's approval. Publishing them is
an irreversible effect. It happens only inside an irreversible step a person approved, for the
items that existed at the approved commit, which the approving ask lists. Closing what the checks
cannot see needs the wall of [agent-credentials.md](agent-credentials.md).

### On the task page

Built for the API: [evidence.md](../daemon/evidence.md#on-the-task-page) describes it.

Later slice 1 draws a result's items under its summary on the task page: images as thumbnails, casts
and videos with a play control, each with its caption and commit. An item made at an older commit
than the branch's head says so. The approving ask's detail shows the same list. This is web view
work, so it starts from a design a person reviewed ([CONTRIBUTING.md](../../CONTRIBUTING.md#ui)).
Captions are agent text. The page prints them as text, never as Markdown or HTML.

### On the pull request

Built: [evidence.md](../daemon/evidence.md#on-the-pull-request) describes it. Images inline in the
body need the bytes on GitHub, which the approval rule gates. See later slice 3 and open question 1.

## The first slice: the `record` command, casts and the API

Built: [evidence.md](../daemon/evidence.md) describes it.

## Later slices

1. Not built. The task page and the approving ask draw the items, from a reviewed design:
   thumbnails, a play control, captions as text.
2. Built for the command line: [previews.md](../daemon/previews.md) describes `priory preview
   TASK`. A Preview button on the task page is not built: it needs a reviewed design, and could
   sit beside the review page's screenshots, or in the task page's header next to the pull request
   link.
3. Not built. Images on the pull request itself, for a public repository. `open-pr` pushes the
   approved items to a ref of the repository and links them in the body. It runs under the step's
   approval, as the rule in [Never secrets](#never-secrets) says. See open question 1 for private
   repositories.
4. Built: [evidence.md](../daemon/evidence.md#before-and-after) describes it. With
   `record_before`, the `record` command also runs at the merge-base, and the review page shows
   the two side by side.
5. Not built. A proof, `evidence-recorded`: a step's outcome is refused until the `record` command
   exited 0 at the head commit.
6. Not built. Images an agent adds itself, behind a person. See open question 2.

## Open questions

1. **Where do bytes for the pull request live?** GitHub has no documented API to attach an image
   to a pull request body. An image pushed to a ref of a private repository and linked as
   `blob/...?raw=true` renders broken in a pull request body, as the author saw on a private
   repository: only `github.com/user-attachments` URLs render there. A bucket adds a credential
   and a public URL. Recommendation: links to the task page in the first slice, and nothing more
   for a private repository. Later slice 3 is for public repositories only, behind the step's
   approval, until GitHub documents an upload.
2. **May an agent add its own screenshots?** An agent's screenshot can show anything its run
   could reach, a token included, and no check reads pixels. Storing it and hiding it until a
   person looks still stores it. Recommendation: not in the first slice. Later slice 6 admits
   them only once a run cannot reach the person's credentials, and then as evidence, never as
   proof.
3. **Should a screenshot be scanned for text?** Optical character recognition would catch a
   printed token sometimes, and adds a heavy dependency and a false sense of safety.
   Recommendation: no. Keep the two doors, and say plainly that no check reads pixels.
4. **Does the preview belong in this note?** It is a running process, not a file, with its own
   room, port and lifetime. Answered: it is listed here as later slice 2, and
   [previews.md](../daemon/previews.md) explains its room, port, lifetime and what the app can
   reach.
