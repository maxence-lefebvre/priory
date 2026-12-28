// TEMPORARY: names what a failing story saw, to find the cause of its random failures on CI.
const trail = [];
const start = { at: 0 };

/** Notes `label` with what `look()` reads now, and the ms since the story started. */
export function mark(label, look = () => null) {
  let seen;
  try {
    seen = look();
  } catch (error) {
    seen = `look failed: ${error.message}`;
  }
  trail.push(`${Math.round(performance.now() - start.at)} ms ${label}: ${JSON.stringify(seen)}`);
}

/** Wraps a story's `play`: a failure's message ends with the trail and what `last(context)` reads then. */
export const probed = (play, last = () => null) => async (context) => {
  trail.length = 0;
  start.at = performance.now();
  try {
    await play(context);
  } catch (error) {
    mark("failed", () => last(context));
    error.message = `${error.message}\nPROBE ${context.title} > ${context.name}\n${trail.join("\n")}\nEND PROBE`;
    throw error;
  }
};
