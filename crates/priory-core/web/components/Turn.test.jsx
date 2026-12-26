import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { GroupHeader, Key, TurnSentence } from "./Turn.jsx";

test("the sentence starts with the party's words, then the daemon's reason", () => {
  assert.equal(renderToStaticMarkup(<TurnSentence party="you" why="which cluster?" />), '<p class="turn"><span class="party">Waits on you:</span> which cluster?</p>');
  assert.equal(renderToStaticMarkup(<TurnSentence party="room" why="short of 4 GB of memory" />), '<p class="turn"><span class="party">Waits for room:</span> short of 4 GB of memory</p>');
  assert.equal(renderToStaticMarkup(<TurnSentence party="nobody" />), '<p class="turn"><span class="party">Done</span></p>');
  assert.equal(renderToStaticMarkup(<TurnSentence party="nobody" why="done: acme/shop#198 merged" />), '<p class="turn"><span class="party">Done:</span> acme/shop#198 merged</p>', "a done task's reason does not say done again");
  assert.equal(renderToStaticMarkup(<TurnSentence party="nobody" why="done" />), '<p class="turn"><span class="party">Done</span></p>');
});

test("a dropped task says Dropped, whichever way its reason starts", () => {
  const said = (why) => renderToStaticMarkup(<TurnSentence party="nobody" why={why} />);
  // The reasons hold.rs gives a task a person drops.
  for (const after of ["the task it waited on could not merge", "its issue left the view", "its issue left the project", "its pre script asked", "the branch it stacks on moved", "its issue closed outside its batch", "its pull request closed"]) {
    assert.equal(said(`dropped by a person after ${after}`), `<p class="turn"><span class="party">Dropped:</span> by a person after ${after}</p>`);
  }
  assert.equal(said("dropped: ENG-300 replaces it"), '<p class="turn"><span class="party">Dropped:</span> ENG-300 replaces it</p>');
  assert.equal(said("dropped"), '<p class="turn"><span class="party">Dropped</span></p>');
});

test("a key breaks only between its parts, its quiet parts marked", () => {
  assert.equal(renderToStaticMarkup(<Key value="schedule:cleanup@2026-12-25T01:00:00Z" />), '<span class="key"><span class="quiet">schedule:</span><wbr/><span>cleanup</span><wbr/><span class="quiet">@2026-12-25T01:00:00Z</span></span>');
});

test("a group header shows its count only when there is one, zero included", () => {
  assert.equal(renderToStaticMarkup(<GroupHeader title="Yours" count={0} />), '<h2 class="gh">Yours<span class="count">0</span></h2>');
  assert.equal(renderToStaticMarkup(<GroupHeader title="Done" />), '<h2 class="gh">Done</h2>');
});
