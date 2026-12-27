// Stands in for shiki/core in the diff bundles: a token gets a class for its colour, since the page's
// policy refuses each style attribute.
export * from "@shikijs/core";
import { createHighlighterCore as create } from "@shikijs/core";

export async function createHighlighterCore(options) {
  const shiki = await create(options);
  return {
    ...shiki,
    codeToTokens(code, tokenOptions) {
      const out = shiki.codeToTokens(code, tokenOptions);
      for (const line of out.tokens) {
        for (const token of line) {
          const name = /^var\(--diffs-(?:token-)?([\w-]+)/.exec(token.color ?? "")?.[1];
          token.color = undefined;
          if (name && name !== "foreground") token.htmlAttrs = { class: `t-${name}` };
        }
      }
      return out;
    },
  };
}
