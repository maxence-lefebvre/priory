use super::*;

/// Each schema change in order: a file at version `n` applies those from index `n` on.
pub(super) const MIGRATIONS: [&str; VERSION as usize] = [
    SCHEMA, SCHEMA_2, SCHEMA_3, SCHEMA_4, SCHEMA_5, SCHEMA_6, SCHEMA_7, SCHEMA_8, SCHEMA_9,
    SCHEMA_10, SCHEMA_11, SCHEMA_12, SCHEMA_13, SCHEMA_14, SCHEMA_15, SCHEMA_16, SCHEMA_17,
    SCHEMA_18, SCHEMA_19, SCHEMA_20, SCHEMA_21, SCHEMA_22, SCHEMA_23, SCHEMA_24, SCHEMA_25,
    SCHEMA_26, SCHEMA_27, SCHEMA_28, SCHEMA_29, SCHEMA_30, SCHEMA_31, SCHEMA_32, SCHEMA_33,
    SCHEMA_34, SCHEMA_35, SCHEMA_36, SCHEMA_37, SCHEMA_38, SCHEMA_39, SCHEMA_40, SCHEMA_41,
    SCHEMA_42, SCHEMA_43, SCHEMA_44, SCHEMA_45, SCHEMA_46, SCHEMA_47, SCHEMA_48, SCHEMA_49,
    SCHEMA_50, SCHEMA_51, SCHEMA_52, SCHEMA_53, SCHEMA_54, SCHEMA_55, SCHEMA_56, SCHEMA_57,
    SCHEMA_58, SCHEMA_59, SCHEMA_60, SCHEMA_61, SCHEMA_62, SCHEMA_63, SCHEMA_64, SCHEMA_65,
    SCHEMA_66, SCHEMA_67, SCHEMA_68, SCHEMA_69, SCHEMA_70, SCHEMA_71, SCHEMA_72, SCHEMA_73,
    SCHEMA_74, SCHEMA_75, SCHEMA_76, SCHEMA_77, SCHEMA_78, SCHEMA_79, SCHEMA_80, SCHEMA_81,
    SCHEMA_82, SCHEMA_83, SCHEMA_84, SCHEMA_85, SCHEMA_86, SCHEMA_87, SCHEMA_88, SCHEMA_89,
    SCHEMA_90, SCHEMA_91, SCHEMA_92, SCHEMA_93, SCHEMA_94, SCHEMA_95, SCHEMA_96, SCHEMA_97,
    SCHEMA_98, SCHEMA_99, SCHEMA_100, SCHEMA_101, SCHEMA_102, SCHEMA_103, SCHEMA_104, SCHEMA_105,
    SCHEMA_106, SCHEMA_107, SCHEMA_108, SCHEMA_109, SCHEMA_110, SCHEMA_111, SCHEMA_112, SCHEMA_113,
    SCHEMA_114, SCHEMA_115, SCHEMA_116, SCHEMA_117, SCHEMA_118, SCHEMA_119, SCHEMA_120, SCHEMA_121,
    SCHEMA_122, SCHEMA_123, SCHEMA_124, SCHEMA_125, SCHEMA_126, SCHEMA_127, SCHEMA_128, SCHEMA_129,
    SCHEMA_130, SCHEMA_131, SCHEMA_132, SCHEMA_133, SCHEMA_134, SCHEMA_135, SCHEMA_136, SCHEMA_137,
    SCHEMA_138, SCHEMA_139, SCHEMA_140, SCHEMA_141, SCHEMA_142, SCHEMA_143, SCHEMA_144, SCHEMA_145,
    SCHEMA_146, SCHEMA_147, SCHEMA_148, SCHEMA_149, SCHEMA_150, SCHEMA_151, SCHEMA_152, SCHEMA_153,
    SCHEMA_154, SCHEMA_155, SCHEMA_156, SCHEMA_157, SCHEMA_158, SCHEMA_159, SCHEMA_160, SCHEMA_161,
    SCHEMA_162, SCHEMA_163, SCHEMA_164, SCHEMA_165, SCHEMA_166, SCHEMA_167, SCHEMA_168, SCHEMA_169,
    SCHEMA_170, SCHEMA_171, SCHEMA_172, SCHEMA_173, SCHEMA_174, SCHEMA_175, SCHEMA_176, SCHEMA_177,
    SCHEMA_178, SCHEMA_179, SCHEMA_180, SCHEMA_181, SCHEMA_182, SCHEMA_183, SCHEMA_184, SCHEMA_185,
    SCHEMA_186, SCHEMA_187, SCHEMA_188, SCHEMA_189, SCHEMA_190, SCHEMA_191, SCHEMA_192, SCHEMA_193,
    SCHEMA_194, SCHEMA_195, SCHEMA_196, SCHEMA_197, SCHEMA_198, SCHEMA_199, SCHEMA_200, SCHEMA_201,
    SCHEMA_202, SCHEMA_203, SCHEMA_204, SCHEMA_205, SCHEMA_206, SCHEMA_207, SCHEMA_208, SCHEMA_209,
    SCHEMA_210, SCHEMA_211, SCHEMA_212, SCHEMA_213, SCHEMA_214, SCHEMA_215, SCHEMA_216, SCHEMA_217,
    SCHEMA_218, SCHEMA_219, SCHEMA_220, SCHEMA_221, SCHEMA_222, SCHEMA_223, SCHEMA_224, SCHEMA_225,
    SCHEMA_226, SCHEMA_227, SCHEMA_228, SCHEMA_229, SCHEMA_230, SCHEMA_231, SCHEMA_232, SCHEMA_233,
    SCHEMA_234, SCHEMA_235, SCHEMA_236, SCHEMA_237, SCHEMA_238, SCHEMA_239, SCHEMA_240, SCHEMA_241,
    SCHEMA_242, SCHEMA_243, SCHEMA_244, SCHEMA_245, SCHEMA_246, SCHEMA_247, SCHEMA_248, SCHEMA_249,
    SCHEMA_250, SCHEMA_251, SCHEMA_252, SCHEMA_253, SCHEMA_254, SCHEMA_255, SCHEMA_256, SCHEMA_257,
    SCHEMA_258, SCHEMA_259, SCHEMA_260, SCHEMA_261, SCHEMA_262, SCHEMA_263, SCHEMA_264, SCHEMA_265,
    SCHEMA_266, SCHEMA_267, SCHEMA_268, SCHEMA_269, SCHEMA_270, SCHEMA_271, SCHEMA_272, SCHEMA_273,
    SCHEMA_274, SCHEMA_275, SCHEMA_276, SCHEMA_277, SCHEMA_278, SCHEMA_279, SCHEMA_280, SCHEMA_281,
    SCHEMA_282, SCHEMA_283, SCHEMA_284, SCHEMA_285, SCHEMA_286,
];

/// What a migration does to the releases before it.
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(dead_code)]
pub(super) enum Kind {
    /// It adds tables, indexes, and columns that are null or have a default. The release before it
    /// also understands every value this one writes into the old columns.
    Additive,
    /// Anything else: no release before it may open the file.
    Rebuild,
}

/// The last migration of the releases that know no `Kind`.
pub(super) const UNDECLARED: usize = 123;

/// The kind of each migration after `UNDECLARED`, in order. One without it does not compile.
pub(super) const KINDS: [Kind; VERSION as usize - UNDECLARED] = [
    // 124 fills its table from the inbox once: a release before it would not keep it current.
    Kind::Rebuild,
    Kind::Additive,
    // 126 swaps a column of `asks`, and writes a reason no release before it knows.
    Kind::Rebuild,
    Kind::Additive,
    Kind::Additive,
    Kind::Additive,
    // 130, 132, 133 and 134 mirror the log: a release before them would leave them behind.
    Kind::Rebuild,
    Kind::Additive,
    Kind::Rebuild,
    Kind::Rebuild,
    Kind::Rebuild,
    // 135 adds triggers on `remote_asks`, which a release before it writes.
    Kind::Rebuild,
    Kind::Additive,
    // 137 fills `report_writes` from `reports` once: a release before it would not keep it current.
    Kind::Rebuild,
    // 138 fills `cloud_firsts` from `runs` once, so a cloud run a release before it starts is missing.
    Kind::Rebuild,
    // 139 keys `attach_prompts` by outbox id, which a release before it merges and deletes alone.
    Kind::Rebuild,
    // 140 rebuilds `run_grants`.
    Kind::Rebuild,
    Kind::Additive,
    // 142 records the branches a cloud sweep kept, which a release before it would not keep current.
    Kind::Rebuild,
    // 143 rewrites rows of `ask_versions` and `remote_asks`.
    Kind::Rebuild,
    // 144 rebuilds `consults`.
    Kind::Rebuild,
    Kind::Additive,
    // 146 marks a trial task in `staged_tasks`, which a release before it would run as a real one.
    Kind::Rebuild,
    // 147 only adds `replies`, which no release before it reads.
    Kind::Additive,
    // 148 adds a trigger on `tasks`, and a release before it would neither raise a woken task nor
    // end the raise on a move.
    Kind::Rebuild,
    // 149 only adds `restarted`, which no release before it reads.
    Kind::Additive,
    // 150 only adds `says`, which a release before it leaves empty.
    Kind::Additive,
    // 151 only adds `claim_holds`: a release before it gives a held task without its hold, as before.
    Kind::Additive,
    // 152 adds triggers on `tasks` that fill `task_touches`, and fills it once.
    Kind::Rebuild,
    // 153 keys `intake_sources` by host, which a release before it cannot write.
    Kind::Rebuild,
    // 154 only adds the pools' tables, which no release before it reads.
    Kind::Additive,
    // 155 only adds `pool_reads`, which no release before it reads.
    Kind::Additive,
    // 156 only adds an inbox index.
    Kind::Additive,
    // 157 only adds `pool_pick_zones`, which no release before it reads.
    Kind::Additive,
    // 158 only adds the skips, off pools and the picker's status, which no release before it reads.
    Kind::Additive,
    // 159 only adds `pool_claims` and its index, which no release before it reads.
    Kind::Additive,
    // 160 only adds an index on `pool_claims`.
    Kind::Additive,
    // 161 only replays the journal clock's value, which a release before it reads and moves alike,
    // except that it sets a still unset clock with no bound, as before.
    Kind::Additive,
    // 162 only adds `pause_ends`: a release before it keeps the pause until `unpause`.
    Kind::Additive,
    // 163 only adds `redirects`: a release before it shows a redirect as a plain answer.
    Kind::Additive,
    // 164 only adds `result_confidence`, `audits` and `audit_blocks`: a release before it shows an
    // audited ask's confidence.
    Kind::Additive,
    // 165 only adds `notices`: a release before it may send a budget notice again.
    Kind::Additive,
    // 166 only adds `kept_runs`: a release before it reads a kept run as ended, and its start
    // kills the kept process as an ended run's.
    Kind::Additive,
    // 167 only adds `task_stops` and fills it: its triggers live in the file, so a release before
    // it keeps the table current, and they write no table that release reads.
    Kind::Additive,
    // 168 only adds `pattern_least`: a release before it shows a pattern from 2 tasks, as before.
    Kind::Additive,
    // 169 only adds `parked_gates`: a release before it times a parked gate out and asks.
    Kind::Additive,
    // 170 only adds `lane_weights`, `lane_holds` and an index: a release before it orders lanes
    // unweighted, and releases a lane's holds one task at a time.
    Kind::Additive,
    // 171 only adds `ask_comment_replies` and `remote_comment_submissions`.
    Kind::Additive,
    // 172 only adds `memory_takeovers`: a release before it lets accepted candidates override the
    // kit, as before.
    Kind::Additive,
    // 173 only adds `export_sends`: a release before it rebuilds a batch in flight from the
    // cursor, as before.
    Kind::Additive,
    // 174 only adds `acks`: a release before it shows every desk item unacknowledged.
    Kind::Additive,
    // 175 only adds `task_state_changes` and the trigger that counts into it: a release before it
    // keeps an acknowledgement through a refailure inside one second, as before.
    Kind::Additive,
    // 176 only adds the index `inbox_by_subject`.
    Kind::Additive,
    // 177 only adds `stall_alarms`. This release drops the row queued at a stall's start unsent,
    // so a release before it sends a stall's push only from a start row still in the queue: a
    // stall this release already saw may push nothing after a downgrade.
    Kind::Additive,
    // 178 only adds `repeats` and `quiet`: a release before it repeats nothing and ignores quiet.
    Kind::Additive,
    // 179 only adds `overlap_holds`: a release before it places overlap holds without a row there,
    // and this release's sweep leaves such a later hold alone.
    Kind::Additive,
    // 180 only adds the index `consults_by_step`.
    Kind::Additive,
    // 181 only adds `consult_reuses`: a release before it counts a reuse as a fresh report.
    Kind::Additive,
    // 182 only adds `picked_tasks`: a release before it marks no pick, so this release does not
    // re-read the issue of a task that release picked.
    Kind::Additive,
    // 183 only adds `review_limits` and the index `pull_requests_open`: a release before it records
    // no reach and shows no notice.
    Kind::Additive,
    // 184 only adds `intake_repos`: a release before it records no repository's poll.
    Kind::Additive,
    // 185 only adds `undelegable_asks`: a release before it records no step there.
    Kind::Additive,
    // 186 only adds `ask_weighs`: a release before it shows a weighed ask to the person.
    Kind::Additive,
    // 187 only adds `person_claims`: a release before it ignores a person's claim.
    Kind::Additive,
    // 188 only adds `written_steps` and an index on `task_ends`: a release before it lists no
    // `takes_text`.
    Kind::Additive,
    // 189 only adds `grant_owners` and its trigger: a grant a release before it acquires reads as a
    // person's, and ends with its holder.
    Kind::Additive,
    // 190 only adds `settle_backfill`: a release before it sends no settles, as before.
    Kind::Additive,
    // 191 only adds `issue_links`: a release before it drops no task when its linked issue closes.
    Kind::Additive,
    // 192 only adds the `runbook_*` tables: a release before it ignores runbook messages, and the
    // first start after it applies them.
    Kind::Additive,
    // 193 only adds `cost_backfill`: a release before it sends no cost, as before.
    Kind::Additive,
    // 194 only adds `diocese_notes`: a release before it sends its own notes' notifications.
    Kind::Additive,
    // 195 only adds `grant_runs`: a release before it counts every held grant in full, as before.
    Kind::Additive,
    // 196 only adds `jams` and `diocese_jams`: a release before it shows no jam and starts no jam
    // agent.
    Kind::Additive,
    // 197 only adds `held_states` and the run and merge mirrors: a release before it
    // shows another runner's task with no state and its runs and merges nowhere, as before.
    Kind::Additive,
    // 198 only adds `task_posts` and `remote_task_posts`: a release before it posts no task and
    // serves no page for another runner's task, as before.
    Kind::Additive,
    // 199 only adds `journal_counts`: a release before it reads every entry once, as before, and
    // leaves the counts it did not apply behind.
    Kind::Additive,
    // 200 only adds `journal_digests`, `wake_reads` and an index: a release before it reads a
    // digest as covering every entry before its put, as before.
    Kind::Additive,
    // 201 only adds an index and the abbot caps' tables: a release before it holds no abbot by
    // its caps, as before.
    Kind::Additive,
    // 202 only adds what an early build of 201 lacked: a release before it reads no notices.
    Kind::Additive,
    // 203 only adds `abbot_states`: a release before it keeps no abbot retired, as before.
    Kind::Additive,
    // 204 only adds `task_subjects`, `claim_subjects` and `claim_ends`: a release before it joins
    // and settles no request by its subject, as before.
    Kind::Additive,
    // 205 only adds `abbot_orders`: a release before it draws the abbots in factory order.
    Kind::Additive,
    // 206 only adds indexes: a release before it keeps them current as it writes.
    Kind::Additive,
    // 207 only adds the report posts' tables: a release before it posts no report and shows only
    // its own, as before.
    Kind::Additive,
    // 208 only adds the abbot status posts' tables: a release before it posts no abbot's status
    // and shows only its own, as before.
    Kind::Additive,
    // 209 only adds `ask_reviews`: a release before it may answer a review ask by its confidence,
    // as before.
    Kind::Additive,
    // 210 only adds `result_links` and `ask_links`: a release before it shows no links, as before.
    Kind::Additive,
    // 211 only adds the indexes `results_by_task` and `tasks_by_key`.
    Kind::Additive,
    // 212 only adds `runner_features` and `runner_wants`: a release before it shows no runner's
    // features or wants.
    Kind::Additive,
    // 213 only adds the indexes `inbox_deciding`, `inbox_unread_reports` and `inbox_offered`.
    Kind::Additive,
    // 214 only adds `step_tokens` and the triggers that keep it, which a release before it fires
    // too: it reads none of it.
    Kind::Additive,
    // 215 only adds `merge_lines`: a release before it counts no lines, and a later sweep counts
    // the merges it saw.
    Kind::Additive,
    // 216 only adds the index `inbox_by_outbox`.
    Kind::Additive,
    // 217 only adds `daemon_factory`: a release before it neither writes nor reads it.
    Kind::Additive,
    // 218 only adds `repairs`: a release before it wakes no worker for a conflict, as before.
    Kind::Additive,
    // 219 only adds `cloud_pushed_branches` and `cloud_trailer_asks`: a release before it polls the
    // branch its prompts named, which a session of a newer prompt never pushes.
    Kind::Additive,
    // 220 only adds `pull_request_links`: a release before it keeps the link on the latest pull
    // request, as before.
    Kind::Additive,
    // 221 only adds `red_heads`: a release before it wakes no task on red checks with no gate.
    Kind::Additive,
    // 222 only adds `runbooks` and `runbook_backfill`: a release before it refuses standalone
    // runbook writes, and each start after it rebuilds each runbook with a message above its mark,
    // after the first upgrade and after a rollback alike.
    Kind::Additive,
    // 223 only adds `runbook_pull_requests`: a release before it refuses a `pull_request` step,
    // and the first start after it rebuilds the runbook that names one.
    Kind::Additive,
    // 224 only adds `runbook_holders`: a release before it opens a runbook without its row, and
    // the first start after it rebuilds every runbook.
    Kind::Additive,
    // 225 only adds `later_checks`: a release before it refuses `check_later`, as an unknown tool.
    Kind::Additive,
    // 226 only adds indexes, which a release before it never reads.
    Kind::Additive,
    // 227 only adds `outbox_resent`, `outbox_typed` and `run_dialogs`: a release before it lets a
    // resent prompt block its task again, shows no dialog's wait, and types no copy of a prompt it
    // typed, as it writes no `outbox_typed` row.
    Kind::Additive,
    // 228 only adds `deploy_holds` and `later_check_waits`. A deploy hold's `holds` row is a `time`
    // hold whose `until` stays null until the deploy, so a release before 228 holds its task until a
    // person releases it, or until the delay's end once 228 wrote it. Its later check's `until` is
    // empty, which such a release shows as `waits until `.
    Kind::Additive,
    // 229 only adds `queue_passes`: a release before it lets no task start ahead of a waiting head,
    // and leaves the rows, which the next pass of a release after it clears or counts.
    Kind::Additive,
    // 230 only adds `outbox_failures`: a release before it records no paste failure, and leaves a
    // prompt whose paste failed `attempted`, as it did.
    Kind::Additive,
    // 231 only adds an index, which a release before it never reads.
    Kind::Additive,
    // 232 only adds `head_reads`: a release before it tells a red head with no read, as before,
    // and leaves the rows, which the next read of a release after it clears.
    Kind::Additive,
    // 233 only adds `pending_answers`: a release before it applies no held answer and refuses
    // none for one. The rows stay, and a release after it applies each waiting one late.
    Kind::Additive,
    // 234 only adds `delivery_answerers`: a release before it passes no answerer to the deliver
    // command, which then names no one, and leaves the rows.
    Kind::Additive,
    // 235 only adds `ask_tasks`, `delivery_collections` and an index: a release before it answers no
    // `tasks/get`, so a session's task reads as unknown, and it delivers every answer at once.
    Kind::Additive,
    // 236 only adds `typeahead` and the triggers that keep it, which write only it.
    Kind::Additive,
    // 237 only adds `visit_lines`: a release before it moves no line, so History counts from the
    // line it last saw, and leaves the rows.
    Kind::Additive,
    // 238 only adds `gate_timeouts`, `moved_wakes` and the triggers that clear them, which write
    // only them: a release before it asks at a timeout with no read of the head, as before.
    Kind::Additive,
    // 239 only adds an index, which a release before it never reads.
    Kind::Additive,
    // 240 only adds `evidence_shots`: a release before it shows no viewport, scheme or before, and
    // its sweep leaves the rows of the items it removes, which name no item again.
    Kind::Additive,
    // 241 only adds `gate_clocks` and the triggers that clear them: a release before it times each
    // gate from when it was stored, as before, and leaves the rows.
    Kind::Additive,
    // 242 only adds `late_says`: a release before it never delivers or refuses a say kept there,
    // so the person hears nothing more of it, and leaves the rows.
    Kind::Additive,
    // 243 only adds `run_scopes`: a release before it ends no run's leftovers, as before, and
    // leaves the rows, which a release after it reads again.
    Kind::Additive,
    // 244 only adds `guides` and `guide_answers`: a release before it serves no guide and leaves
    // the rows, and a guide it left running reads as stopped by the next release.
    Kind::Additive,
    // 245 only adds `run_dialog_screens` and the trigger that clears it: a release before it
    // answers no dialog, ends no run a dialog holds, and leaves the rows.
    Kind::Additive,
    // 246 only adds `ask_attachments`: a release before it shows no attached plan and checks no
    // answer against one.
    Kind::Additive,
    // 247 only adds `review_drafts` and `reviews`: a release before it shows no review comment,
    // applies no held review and posts none to GitHub. The rows stay. Its answer, held in
    // `pending_answers`, applies or is undone alone there, and a release after it then sends the
    // review only when that answer applied.
    Kind::Additive,
    // 248 only adds `claim_says`, `say_origins`, `say_speakers` and an index: a release before it
    // carries no says, as before, and leaves the rows.
    Kind::Additive,
    // 249 only adds `jam_heads`: a release before it names another runner's jam by its task
    // number, as before, and leaves the rows.
    Kind::Additive,
    // 250 only adds `result_heads`: a release before it judges a lower gate at its newest head, as
    // before, and leaves the rows.
    Kind::Additive,
    // 251 only adds `ask_pictures` and `picture_bytes`: a release before it shows no picture,
    // checks no answer against one and leaves the rows.
    Kind::Additive,
    // 252 only adds the copies of other runners' pictures and their parts, wants and sends: a
    // release before it shows no other runner's picture and leaves the rows.
    Kind::Additive,
    // 253 only adds indexes.
    Kind::Additive,
    // 254 only adds `step_stages`: a release before it names no stage and leaves the rows.
    Kind::Additive,
    // 255 only adds `claim_waits` and the triggers that keep it, which write only it: a release
    // before it raises no alarm for a claim that never came back.
    Kind::Additive,
    // 256 only adds `doings` and `doing_posts`: a release before it serves no `doing` and posts
    // none, and leaves the rows.
    Kind::Additive,
    // 257 only adds the tables of a plan approved before its task: a release before it carries no
    // approval over, so the approval step asks as before, and leaves the rows.
    Kind::Additive,
    // 258 only adds `drained`: a release before it acknowledges each message alone, as before,
    // and leaves the rows.
    Kind::Additive,
    // 259 only adds `review_events`: a release before it posts every review as a comment, and one
    // on a pull request no task holds not at all.
    Kind::Additive,
    // 260 only adds indexes, which a release before it keeps current.
    Kind::Additive,
    // 261 only adds `table_revisions` and the triggers that count into it, which fire on a release
    // before it too.
    Kind::Additive,
    // 262 only adds `head_read_runs`: a release before it lists no workflow runs at a head, so its
    // gate decides by the names of the running checks, as before, and leaves the rows.
    Kind::Additive,
    // 263 only adds indexes and counting triggers, which a release before it keeps current.
    Kind::Additive,
    // 264 only adds `starts`. A release before it ignores the table, makes each worktree inside its
    // pass and can run a task whose row this one left, so the row alone never lets this one remove
    // a folder: a run of the task after the row keeps it, as does any change git shows in it.
    Kind::Additive,
    // 265 adds `undoable_options`: a release before it fills none, which holds no answer for undo.
    Kind::Additive,
    // 266 only adds an index and counting triggers, which a release before it keeps current.
    Kind::Additive,
    // 267 only adds `api_errors`: a release before it hooks no `StopFailure` and ignores the rows.
    Kind::Additive,
    // 268 only adds `pending_acts`, `ask_takebacks`, `fold_members` and `fold_returns`: a release
    // before it applies no held Seen or hand-over and marks no return. The rows stay, and a release
    // after it applies each waiting act late.
    Kind::Additive,
    // 269 only adds `subagent_reads`, `step_tokens_1h` and the triggers that keep it: a release
    // before it reads no subagent transcripts and prices every cache write at the 5 minute price.
    Kind::Additive,
    // 270 only adds `commitless_gates` and the trigger that forgets a row: a release before it
    // writes none, and the trigger still forgets a row when that release moves the task.
    Kind::Additive,
    // 271 only adds the tables of another runner's task detail and screen: a release before it
    // neither wants nor sends one, and leaves the rows.
    Kind::Additive,
    // 272 only adds `evidence_befores`: a release before it runs each `record` command at the head
    // alone, as before, and leaves the rows.
    Kind::Additive,
    // 273 only adds `previews`: a release before it starts none and leaves the rows, and the next
    // start of this one ends what they name.
    Kind::Additive,
    // 274 only adds the tables of moves. A release before it sends no offer and answers none, so
    // it leaves them empty, and an offer it reads waits in its inbox as `ignored`.
    Kind::Additive,
    // 275 only adds the report heads and the triggers that keep their counts: a release before it
    // keeps those current, and a report it writes first has no writer or series.
    Kind::Additive,
    // 276 only adds the report titles and the triggers that keep them: a release before it keeps
    // those current too, and reads no headline or line.
    Kind::Additive,
    // 277 only adds `stopped_watches` and the trigger that forgets a row: a release before it wakes
    // the worker on a `stop` as before, and leaves the rows.
    Kind::Additive,
    // 278 only adds `claim_say_refusals`: a release before it sends no refusal in a held, so
    // its tasks' pages keep Say, and leaves the rows.
    Kind::Additive,
    // 279 only adds `action_results`: a release before it refuses a factory with `result`, so it
    // writes no row, and leaves the rows.
    Kind::Additive,
    // 280 only adds the comment anchors and the open-thread counts its triggers keep: a release
    // before it stores no anchor, shows a thread on a row as before, and hides one on another part.
    Kind::Additive,
    // 281 only adds `abbot_deliveries`: a release before it refuses a comment on an ended task, so
    // it writes no row, and a row left unpublished waits for the next release.
    Kind::Additive,
    // 282 only adds `report_reads`: a release before it marks no report read, and a report it
    // writes meanwhile is unread once this release opens the file again.
    Kind::Additive,
    // 283 only adds `journal_abouts` and the trigger that drops a row with its entry: a release
    // before it keeps no report with a message, whose talk then shows the words alone.
    Kind::Additive,
    // 284 only adds `say_news`: a release before it shows no say during a turn, and types each
    // say after the turn, as before.
    Kind::Additive,
    // 285 only adds `run_accounts`: a release before it starts every run on the main account,
    // resumes a session of another account there too, and leaves the rows.
    Kind::Additive,
    // 286 only adds `dropped_sessions`: a release before it resumes a dropped session again, and
    // leaves the rows.
    Kind::Additive,
];

/// The oldest schema that opens a file once the migrations `from` to `VERSION` ran on it, when
/// `floor` was the oldest before, or 0 for none.
pub(super) fn floor_after(from: i64, floor: i64) -> i64 {
    let rebuilt = KINDS.iter().rposition(|kind| *kind == Kind::Rebuild);
    let rebuilt = rebuilt.map_or(UNDECLARED, |at| UNDECLARED + at + 1) as i64;
    match floor {
        _ if from < rebuilt => rebuilt,
        0 => from,
        floor => floor,
    }
}
