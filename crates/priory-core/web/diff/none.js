// Stands in for what the review page never uses: the other highlighter, its themes and WebAssembly.
export default {};
export const bundledLanguages = {};
export const themes = { getTheme() {} };
const unused = () => {
  throw new Error("left out of the diff bundle");
};
export { unused as createTwoFilesPatch, unused as diffChars, unused as diffWordsWithSpace, unused as createOnigurumaEngine, unused as codeToTokens, unused as isSupportedLanguage, unused as registerLanguages, unused as LiveTokenizer };
