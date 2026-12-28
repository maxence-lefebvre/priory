// Settings, Appearance (DESIGN.md, Settings): the mode, the theme, the keys and the review's guide,
// each kept on this device.
import { memo, useState } from "react";
import { pick } from "../appearance.js";
import { Icon } from "../components/Icon.jsx";
import { KeysBox, openKeys } from "../components/KeysSheet.jsx";
import { Said, SetRow, useSaid } from "../components/SetRow.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { useStore } from "../hooks/useData.js";
import { guideOnOpen, keepGuideOnOpen } from "../review.js";
import { store } from "../store.js";
import { DeskPreview } from "./Desk.jsx";

const THEMES = [
  ["cobalt", "Cobalt", "The default. Ink on white, cobalt for actions and your turn, red for what stopped."],
  ["graphite", "Graphite", "A grey ramp, ink actions and one amber for what waits on you."],
  ["indigo", "Indigo", "Ink emphasis with an indigo action."],
  ["ink", "Ink", "Monochrome. What needs you is printed in solid ink."],
  ["parchment", "Parchment", "Parchment and iron-gall ink, rubric red and lapis."],
  ["abbey", "Abbey", "Vellum, lapis and gold, rubric red."],
  ["slate", "Slate", "Cool blue-grey grounds, one gold for your turn and crimson for what stopped."],
];
const MODES = [["system", "System"], ["light", "Light"], ["dark", "Dark"]];
const MODE_LINES = { system: "Follows this device's system.", light: "Light, whatever the system says.", dark: "Dark, whatever the system says." };

/** Whether the theme cards are open, so a refresh or a move between groups keeps them. */
export const themesOpen = store(false);

export const themeName = (key) => THEMES.find(([name]) => name === key)?.[1] ?? "Cobalt";
export const modeWords = (key) => MODES.find(([name]) => name === key)?.[1] ?? "System";

// Space or Enter picks a theme, which is no button.
const pickKey = (event, choose) => {
  if (event.key !== " " && event.key !== "Enter") return;
  event.preventDefault();
  choose();
};

const ThemeCards = memo(function ThemeCards({ theme, onPick }) {
  return (
    <div className="themes" role="radiogroup" aria-label="Theme">{THEMES.map(([key, name, line]) =>
      <div key={key} className="theme" role="radio" tabIndex={0} aria-checked={theme === key ? "true" : "false"} aria-label={name} onClick={() => onPick(key)} onKeyDown={(event) => pickKey(event, () => onPick(key))}>
        <div className="previews" aria-hidden="true" inert>
          <div className="preview" data-theme={key} data-mode="light"><DeskPreview /></div>
          <div className="preview" data-theme={key} data-mode="dark"><DeskPreview /></div></div>
        <span className="name">{name}<span className="radio" /></span><p>{line}</p></div>)}</div>
  );
});

/** The mode and the theme, each with Undo for 5 s after a pick, then the keys and the guide. */
export const AppearanceRows = memo(function AppearanceRows() {
  const root = document.documentElement;
  const [{ mode, theme }, set] = useState(() => ({ mode: root.dataset.mode || "system", theme: root.dataset.theme || "cobalt" }));
  const [modeSaid, sayMode, dropMode] = useSaid();
  const [themeSaid, sayTheme, dropTheme] = useSaid();
  const open = useStore(themesOpen);
  const choose = (name, value) => {
    pick(name, value);
    set({ mode: root.dataset.mode, theme: root.dataset.theme });
  };
  const pickMode = (value) => {
    if (value === mode) return;
    choose("mode", value);
    sayMode(`${modeWords(value)}, on this device.`, mode);
  };
  const pickTheme = (value) => {
    if (value === theme) return;
    choose("theme", value);
    sayTheme(`${themeName(value)}, on this device.`, theme);
  };
  const undo = (name, said, drop) => {
    choose(name, said.undo);
    drop();
  };
  return (
    <>
      <SetRow className="setwide" title={<span id="mode-label">Mode</span>} line={MODE_LINES[mode]} said={modeSaid ? <Said said={modeSaid} onUndo={() => undo("mode", modeSaid, dropMode)} /> : null}>
        <Segmented options={MODES} value={mode} onPick={pickMode} labelledBy="mode-label" />
      </SetRow>
      <SetRow className="setwide" title="Theme" line={`${themeName(theme)}. A theme changes colour and type only; every page keeps its layout.`} said={themeSaid ? <Said said={themeSaid} onUndo={() => undo("theme", themeSaid, dropTheme)} /> : null}>
        <button type="button" className="btn secondary" aria-expanded={open ? "true" : "false"} aria-controls="theme-cards" onClick={() => themesOpen.set(!open)}>{open ? "Hide themes" : "Choose a theme"}<Icon name={open ? "chevron-up" : "chevron-down"} size="s15" /></button>
      </SetRow>
      {open ? <div id="theme-cards" className="setcards"><ThemeCards theme={theme} onPick={pickTheme} /></div> : null}
      <SetRow className="setwide" title="Keyboard shortcuts" line="J and K move, a digit answers, Z undoes. On this device.">
        <button type="button" className="btn secondary" onClick={openKeys}><Icon name="keyboard" size="s15" />See the keys</button>
      </SetRow>
      <KeysBox className="setrow setcheck" />
      <GuideBox />
    </>
  );
});

/** Whether a review's guide starts as the review opens, on this device. */
const GuideBox = memo(function GuideBox() {
  const [on, setOn] = useState(guideOnOpen);
  const change = (next) => {
    keepGuideOnOpen(next);
    setOn(next);
  };
  return <label className="setrow setcheck"><input type="checkbox" checked={on} onChange={(event) => change(event.target.checked)} /><span>Start a review&apos;s guide when the review opens, on this device</span></label>;
});
