// Finds where a fault's patch changes code, and puts a probe at the top of each function it
// changes, so a search can say whether it ever ran the fault's code.

/**
 * The files a patch changes. Each edit names a line of the patched file: the line it adds, or for
 * a removed line, the line that now stands in its place.
 */
export function changes(patch) {
  const files = [];
  let file = null;
  let line = 0;
  for (const text of patch.split("\n")) {
    if (text.startsWith("diff --git ")) {
      file = null;
    } else if (text.startsWith("+++ ")) {
      const path = text.slice(4).replace(/^b\//, "");
      file = { path, edits: [], deleted: path === "/dev/null" };
      files.push(file);
    } else if (text.startsWith("@@")) {
      const start = /\+(\d+)/.exec(text);
      line = start ? Number(start[1]) : 0;
    } else if (file && text.startsWith("+") && !text.startsWith("+++")) {
      file.edits.push({ line, text: text.slice(1), removed: false });
      line += 1;
    } else if (file && text.startsWith("-") && !text.startsWith("---")) {
      file.edits.push({ line, text: text.slice(1), removed: true });
    } else if (file && text.startsWith(" ")) {
      line += 1;
    }
  }
  return files;
}

/** Whether a line can change what the program does. Blank lines, comments and `use` cannot. */
function inert(text) {
  const t = text.trim();
  return t === "" || t.startsWith("//") || t.startsWith("/*") || t.startsWith("*") || /^(pub(\([^)]*\))?\s+)?use\s/.test(t);
}

// A function's signature, possibly with a body open on the same line.
const SIGNATURE = /^\s*(pub(\([^)]*\))?\s+)?(default\s+)?(const\s+)?(async\s+)?(unsafe\s+)?(extern\s+"[^"]*"\s+)?fn\s+\w+/;

/**
 * Each function of a Rust file: the line of its signature, the line its body opens on, and the
 * line it closes on, all counted from 1. Braces in strings and comments are not told apart from
 * code, so a string with a lone brace can end a body early.
 */
export function functions(source) {
  const lines = source.split("\n");
  const found = [];
  for (let i = 0; i < lines.length; i++) {
    if (!SIGNATURE.test(lines[i])) continue;
    const konst = /\bconst\s+fn\b/.test(lines[i]);
    // The body opens on the first line from the signature that ends with `{`, before any `;`.
    let open = -1;
    for (let j = i; j < lines.length; j++) {
      const t = lines[j].replace(/\/\/.*$/, "").trimEnd();
      if (t.endsWith("{")) {
        open = j;
        break;
      }
      if (t.endsWith(";")) break;
    }
    if (open < 0) continue;
    let depth = 0;
    let close = -1;
    for (let j = open; j < lines.length && close < 0; j++) {
      const t = lines[j].replace(/\/\/.*$/, "");
      for (const c of t) {
        if (c === "{") depth += 1;
        if (c === "}") {
          depth -= 1;
          if (depth === 0) {
            close = j;
            break;
          }
        }
      }
    }
    if (close < 0) continue;
    found.push({ signature: i + 1, open: open + 1, close: close + 1, konst });
  }
  return found;
}

/**
 * Where to put probes in one patched Rust file: `probes` holds the line each probe goes after,
 * and `blind` counts changed lines no probe covers, outside any function or in a `const fn`.
 */
export function plan(source, edits) {
  const fns = functions(source);
  const probes = new Set();
  let blind = 0;
  for (const { line: n, text } of edits) {
    if (inert(text)) continue;
    // The innermost function whose signature or body holds the line.
    const holder = fns
      .filter((f) => f.signature <= n && n <= f.close)
      .sort((a, b) => b.signature - a.signature)[0];
    if (!holder || holder.konst || holder.open === holder.close) blind += 1;
    else probes.add(holder.open);
  }
  return { probes: [...probes].sort((a, b) => a - b), blind };
}

/** The statement a probe adds: once per process, it makes a file named `id` in PRIORY_FAULT_PROBES. */
export function statement(id) {
  return (
    `{ static PROBE: std::sync::Once = std::sync::Once::new(); PROBE.call_once(|| { ` +
    `if let Some(dir) = std::env::var_os("PRIORY_FAULT_PROBES") { ` +
    `let _ = std::fs::write(std::path::Path::new(&dir).join(${JSON.stringify(id)}), ""); } }); }`
  );
}

/** The file with a probe after each of the lines, named `prefix-<line>`. */
export function insert(source, after, prefix) {
  const lines = source.split("\n");
  for (const n of [...after].sort((a, b) => b - a)) {
    lines.splice(n, 0, statement(`${prefix}-${n}`));
  }
  return lines.join("\n");
}
