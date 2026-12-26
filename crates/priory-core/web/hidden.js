// A character that shows nothing or reorders text, such as a zero-width space, a line separator, a
// soft hyphen, a variation selector, a tag, a Hangul filler, a blank Braille cell, a control byte or a
// bidirectional override. An emoji keeps its own presentation selector and the joiners between its
// parts. A digit, # or * is an emoji too, but keeps the selector only in a keycap such as 1️⃣:
// `user1` and `user1` with a selector must not read the same. Agent text and the review's code are
// both marked with it.
export const HIDDEN = /(?![\n\t])(?!(?<=(?![0-9#*])\p{Emoji})\uFE0F)(?!(?<=[0-9#*])\uFE0F(?=\u20E3))(?!(?<=\p{Extended_Pictographic}[\uFE0F\p{Emoji_Modifier}]?)\u200D(?=\p{Extended_Pictographic}))[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\u2800]/gu;

/** A character's code point as `U+200B`. */
export const codeOf = (char) => `U+${char.codePointAt(0).toString(16).toUpperCase().padStart(4, "0")}`;
