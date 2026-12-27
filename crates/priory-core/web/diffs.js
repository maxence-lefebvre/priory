// A file of the server's diff as the diff library's own parsed form. It skips patch text, so no line of
// a file can pass for a patch header, and it marks the characters a reader cannot see.
import { HIDDEN, codeOf } from "./hidden.js";

const LANGS = {
  rust: ["rs"], typescript: ["ts", "mts", "cts"], tsx: ["tsx"], javascript: ["js", "mjs", "cjs"], jsx: ["jsx"], css: ["css"],
  html: ["html", "htm"], json: ["json"], toml: ["toml"], yaml: ["yaml", "yml"], sql: ["sql"], python: ["py"],
  shellscript: ["sh", "bash", "zsh"], nix: ["nix"], terraform: ["tf", "tfvars"], markdown: ["md"],
};
export const LANGUAGES = Object.keys(LANGS);
const LANG_OF = new Map(Object.entries(LANGS).flatMap(([lang, ends]) => ends.map((end) => [end, lang])));
const nameOf = (path) => path.split("/").pop();
export const langOf = (path) => {
  const name = nameOf(path);
  return name.includes(".") ? LANG_OF.get(name.split(".").pop().toLowerCase()) ?? "text" : "text";
};

/**
 * `text` with each hidden character drawn as `«U+202E»`, and how many it held. A carriage return
 * at the end stays, as git keeps it on a line that ends CRLF; one anywhere else would draw a row of
 * its own and move every later line number, so it is marked too.
 */
export function marked(text) {
  let hidden = 0;
  const ending = text.endsWith("\r") ? "\r" : "";
  const shown = text.slice(0, text.length - ending.length).replace(HIDDEN, (char) => (hidden++, `«${codeOf(char)}»`));
  return { text: shown + ending, hidden };
}

const bare = (text) => text.replace(/\r$/, "");

/** Whether `hunks` change only line endings: each change's removed lines are its added lines but for a final CR. */
export function endingsOnly(hunks) {
  const removed = [];
  const added = [];
  for (const hunk of hunks) {
    for (const line of hunk.lines) {
      if (line.kind === "delete") removed.push(line.text);
      else if (line.kind === "add") added.push(line.text);
    }
  }
  return added.length > 0 && added.length === removed.length && added.some((text, at) => text !== removed[at]) && added.every((text, at) => bare(text) === bare(removed[at]));
}

export const CUT = " «line cut at 4 KB»";

/**
 * `diff`, one read of `GET /api/tasks/{id}/diff`, as `FileDiffMetadata`, with `hidden`, the hidden
 * characters it marked, and `cut`, the lines the server cut. `cacheKey` names this version of it.
 */
export function toFileDiff({ path, old_path: oldPath, status, hunks = [], old_mode: oldMode, new_mode: newMode, old_blob: oldBlob, new_blob: newBlob }, cacheKey) {
  const file = {
    name: path, prevName: oldPath ?? undefined, lang: langOf(path), cacheKey, isPartial: true, hunks: [],
    type: status === "added" ? "new" : status === "deleted" ? "deleted" : oldPath && oldPath !== path ? (hunks.length ? "rename-changed" : "rename-pure") : "change",
    prevMode: oldMode, mode: newMode, prevObjectId: oldBlob, newObjectId: newBlob,
    additionLines: [], deletionLines: [], additionCharacterCount: 0, deletionCharacterCount: 0, splitLineCount: 0, unifiedLineCount: 0,
    hidden: 0, cut: 0, endings: endingsOnly(hunks),
  };
  let end = 0;
  for (const { old_start: oldStart, new_start: newStart, old_lines: oldLines, new_lines: newLines, header, lines } of hunks) {
    // As git prints it: a side of no lines names the line before the hunk.
    const hunk = {
      additionStart: newLines === 0 ? newStart - 1 : newStart, deletionStart: oldLines === 0 ? oldStart - 1 : oldStart, additionLines: 0, deletionLines: 0, additionCount: 0, deletionCount: 0,
      additionLineIndex: file.additionLines.length, deletionLineIndex: file.deletionLines.length,
      hunkContent: [], hunkContext: marked(header ?? "").text, splitLineCount: 0, unifiedLineCount: 0, noEOFCRAdditions: false, noEOFCRDeletions: false,
    };
    let block;
    for (const line of lines) {
      const type = line.kind === "context" ? "context" : "change";
      if (block?.type !== type) {
        const at = { additionLineIndex: file.additionLines.length, deletionLineIndex: file.deletionLines.length };
        block = type === "context" ? { type, lines: 0, ...at } : { type, additions: 0, deletions: 0, ...at };
        hunk.hunkContent.push(block);
      }
      const shown = marked(line.text);
      file.hidden += shown.hidden;
      if (line.clipped) file.cut++;
      const text = (line.clipped ? shown.text + CUT : shown.text) + (line.no_newline ? "" : "\n");
      if (line.kind !== "delete") {
        file.additionLines.push(text);
        file.additionCharacterCount += text.length;
        hunk.additionCount++;
        if (line.no_newline) hunk.noEOFCRAdditions = true;
      }
      if (line.kind !== "add") {
        file.deletionLines.push(text);
        file.deletionCharacterCount += text.length;
        hunk.deletionCount++;
        if (line.no_newline) hunk.noEOFCRDeletions = true;
      }
      if (line.kind === "context") {
        block.lines++;
      } else if (line.kind === "add") {
        block.additions++;
        hunk.additionLines++;
      } else {
        block.deletions++;
        hunk.deletionLines++;
      }
    }
    for (const part of hunk.hunkContent) {
      hunk.splitLineCount += part.type === "context" ? part.lines : Math.max(part.additions, part.deletions);
      hunk.unifiedLineCount += part.type === "context" ? part.lines : part.additions + part.deletions;
    }
    const before = hunk.additionStart - (hunk.additionCount ? 1 : 0);
    hunk.collapsedBefore = Math.max(before - end, 0);
    end = before + hunk.additionCount;
    for (const side of ["split", "unified"]) {
      hunk[`${side}LineStart`] = file[`${side}LineCount`] + hunk.collapsedBefore;
      file[`${side}LineCount`] += hunk.collapsedBefore + hunk[`${side}LineCount`];
    }
    file.hunks.push(hunk);
  }
  return file;
}

/** The hunks of two reads of one file, the second read on from `next`: a hunk cut by the first starts the second with its header again. */
export function joined(first, more) {
  if (!first) return more;
  const hunks = [...first.hunks];
  const [head, ...rest] = more.hunks;
  const last = hunks.at(-1);
  if (head && last && head.old_start === last.old_start && head.new_start === last.new_start) hunks[hunks.length - 1] = { ...last, lines: [...last.lines, ...head.lines] };
  else if (head) hunks.push(head);
  return { ...more, hunks: [...hunks, ...rest] };
}
