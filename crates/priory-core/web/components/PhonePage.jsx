// What a list's page draws on a phone: its top, then its panel.
import { memo } from "react";
import { usePlace } from "../pages/place.js";
import { openAdd } from "./AddSheet.jsx";
import { Connection, FactoryName, SettingsLink } from "./Frame.jsx";
import { Icon } from "./Icon.jsx";
import { SearchButton } from "./SearchButton.jsx";

/** Add on a phone's page top, after Search: the bottom bar holds only the places. */
export const AddIcon = memo(function AddIcon() {
  return <button type="button" className="iconbtn" data-action="add-open" aria-label="Add task" aria-keyshortcuts="N" aria-haspopup="dialog" onClick={openAdd}><Icon name="plus" size="s20" /></button>;
});

/** A list's top on a phone: its title, then the search, Add, the factory's name and Settings. */
export const PageTop = memo(function PageTop({ title }) {
  const factory = usePlace()?.factory;
  return <div className="top"><h1>{title}</h1><span className="sp" /><Connection /><SearchButton compact /><AddIcon /><FactoryName factory={factory} /><SettingsLink /></div>;
});

/**
 * A page's top with a back link to `href`, named `label`, or with its `title`. On a phone it holds
 * the search's button and Add too, as the wide top bar does. `children`, such as a task's More, sit before them.
 */
export const BackTop = memo(function BackTop({ href, label, title, children }) {
  const compact = usePlace()?.size === "compact";
  const lead = href ? <a className="back" href={href}><Icon name="chevron-left" size="s22" />{label}</a> : <h1>{title}</h1>;
  return <div className="top">{lead}{compact ? <><span className="sp" />{children}<SearchButton compact /><AddIcon /></> : children}</div>;
});

/** `kind` is a class beside `panel`, such as Reports' own. `rest` holds a data attribute app.css matches. */
export const Panel = memo(function Panel({ label, kind, children, ...rest }) {
  return <div className={kind ? `panel ${kind}` : "panel"} role="region" aria-label={label} {...rest}>{children}</div>;
});
