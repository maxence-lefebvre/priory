// Agent text and times. Agent text is untrusted: JSX escapes it.
import { memo } from "react";
import { autolink } from "../links.js";
import { age } from "../times.js";
import { useLinks } from "../hooks/useData.js";
import { useMinute } from "../hooks/useScreen.js";

/** The spans of `autolink` as text and links. A span's place in the text is its identity. */
export const spanNodes = (spans) => spans.map((span, at) => (span.url ? <a key={at} className="autolink" href={span.url} rel="noopener noreferrer" target="_blank">{span.text}</a> : span.text));

/** `text` with the factory's autolinks. */
export const Linked = memo(function Linked({ text, repo = null }) {
  return spanNodes(autolink(String(text ?? ""), useLinks(), repo));
});

/** A sentence's `code` spans, as the tool template writes them. */
export const Words = ({ text }) => String(text ?? "").split(/`([^`]+)`/).map((part, at) => (at % 2 ? <code key={at}>{part}</code> : part));

export const Time = memo(function Time({ iso, text }) {
  useMinute();
  return <time dateTime={iso} title={iso ? new Date(iso).toString() : ""}>{text ?? age(iso)}</time>;
});
