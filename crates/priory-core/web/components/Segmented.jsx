// A segmented control (DESIGN.md) as a radio group: one tab stop, on the checked option, and the
// arrow keys, Home and End move the choice and the focus together.
import { memo, useRef } from "react";
import { Icon } from "./Icon.jsx";

/** The index the key `key` moves to from `at` among `count` options, or null for another key. */
export function roved(key, at, count) {
  const from = Math.max(at, 0);
  switch (key) {
    case "ArrowRight":
    case "ArrowDown":
      return (from + 1) % count;
    case "ArrowLeft":
    case "ArrowUp":
      return (from - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

/** `label` names the group, or `labelledBy` names the id of the heading that does. An option's third part is its icon. */
export const Segmented = memo(function Segmented({ options, value, onPick, label, labelledBy, className = "seg" }) {
  const group = useRef(null);
  const onKeyDown = (event) => {
    const next = roved(event.key, options.findIndex(([name]) => name === value), options.length);
    if (next === null) return;
    event.preventDefault();
    onPick(options[next][0]);
    group.current?.querySelectorAll('[role="radio"]')[next]?.focus();
  };
  return (
    <div ref={group} className={className} role="radiogroup" aria-label={label} aria-labelledby={labelledBy}>
      {options.map(([name, text, icon]) => (
        <button key={name} type="button" role="radio" aria-checked={value === name} tabIndex={value === name ? 0 : -1} onClick={() => onPick(name)} onKeyDown={onKeyDown}>{icon ? <Icon name={icon} size="s15" /> : null}{text}</button>
      ))}
    </div>
  );
});
