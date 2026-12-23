// Parses agent markdown off the page's thread, so md.js can stop a text that takes too long.
import { treeOf } from "./md.js";

// A browser cannot copy a tree as deep as 2,000 nested quotes, so the worker sends null for it.
const MAX_DEPTH = 500;
const tooDeep = (tree) => {
  const stack = [[tree, 0]];
  while (stack.length) {
    const [node, depth] = stack.pop();
    if (depth > MAX_DEPTH) return true;
    for (const child of node.children ?? []) stack.push([child, depth + 1]);
  }
  return false;
};

self.onmessage = ({ data }) => {
  const tree = treeOf(data);
  try {
    self.postMessage(tree && tooDeep(tree) ? null : tree);
  } catch {
    self.postMessage(null);
  }
};
self.postMessage("ready");
