// A character that shows nothing or reorders text, such as a zero-width space, a line separator, a
// soft hyphen, a variation selector, a tag, a Hangul filler, a blank Braille cell, a control byte or a
// bidirectional override. An emoji keeps its own presentation selector and the joiners between its
// parts. Agent text and the review's code are both marked with it.
export const HIDDEN = /(?![\n\t])(?!(?<=\p{Emoji})\uFE0F)(?!(?<=\p{Extended_Pictographic}[\uFE0F\p{Emoji_Modifier}]?)\u200D(?=\p{Extended_Pictographic}))[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\u2800]/gu;

/** A character's code point as `U+200B`. */
export const codeOf = (char) => `U+${char.codePointAt(0).toString(16).toUpperCase().padStart(4, "0")}`;
