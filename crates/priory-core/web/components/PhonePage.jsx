// What a list's page draws on a phone: its top, then its panel.
import { memo } from "react";
import { usePlace } from "../pages/place.js";
import { Connection, SettingsLink } from "./Frame.jsx";
import { Icon } from "./Icon.jsx";
import { MenuButton } from "./MenuButton.jsx";
import { SearchButton } from "./SearchButton.jsx";

/** A list's top on a phone: its title, then the search, the factory's name, which opens its menu, and Settings. */
export const PageTop = memo(function PageTop({ title }) {
  const factory = usePlace()?.factory;
  return <div className="top"><h1>{title}</h1><span className="sp" /><Connection /><SearchButton compact /><MenuButton factory={factory} /><SettingsLink /></div>;
});

/**
 * A page's top with a back link to `href`, named `label`, or with its `title`. On a phone it holds
 * the search's button too, as the wide top bar does. `children`, such as a task's More, sit before it.
 */
export const BackTop = memo(function BackTop({ href, label, title, children }) {
  const compact = usePlace()?.size === "compact";
  const lead = href ? <a className="back" href={href}><Icon name="chevron-left" size="s22" />{label}</a> : <h1>{title}</h1>;
  return <div className="top">{lead}{compact ? <><span className="sp" />{children}<SearchButton compact /></> : children}</div>;
});

/** `kind` is a class beside `panel`, such as Reports' own. `rest` holds a data attribute app.css matches. */
export const Panel = memo(function Panel({ label, kind, children, ...rest }) {
  return <div className={kind ? `panel ${kind}` : "panel"} role="region" aria-label={label} {...rest}>{children}</div>;
});
