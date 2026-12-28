// Costs (DESIGN.md, Costs panel), History's Costs tab: what the factory spent this week against
// last week, by day, workflow and task, what it cost the person, and whose costs have not reached
// this machine, from /api/costs and /api/attention.
import { Fragment, memo, useEffect, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { SPLITS, attentionView, cellOf, costTiles, costliest, coverage, dayRows, scoreTable, shares, splitTable, weekChart, weekHead, weekSpan } from "../costs.js";
import { replace } from "../router.js";
import { costs as costsRead } from "../reads/costs.js";
import { taskHref, taskLabel } from "../tasks.js";
import { ago, date } from "../times.js";
import { Icon } from "../components/Icon.jsx";
import { Meter } from "../components/Meter.jsx";
import { PageState } from "../components/PageState.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { Time } from "../components/Text.jsx";
import { WeekChart } from "../components/WeekChart.jsx";
import { useStore } from "../hooks/useData.js";
import { useAttention, useCosts } from "../hooks/useCosts.js";
import { useMinute } from "../hooks/useScreen.js";
import { failureWords, onSignOut, session } from "../session.js";

// The split the person picked last, kept from one visit to the next until a sign-out.
let picked = "workflow";
onSignOut(() => { picked = "workflow"; });

const TRENDS = { up: "trending-up", down: "trending-down" };

/** Where the Costs tab opens on `machine`, or on every machine. */
const costsHref = (machine) => (machine ? `/history?lens=costs&machine=${encodeURIComponent(machine)}` : "/history?lens=costs");

const Delta = ({ delta }) => (delta ? <span className="delta">{TRENDS[delta.direction] ? <Icon name={TRENDS[delta.direction]} size="s13" /> : null}{delta.text}</span> : <span className="delta">No change to show</span>);

const Stat = memo(function Stat({ tile }) {
  return <div className="stat"><span className="lbl">{tile.label}</span><span className="val num">{tile.value}</span>{"delta" in tile ? <Delta delta={tile.delta} /> : <span className="delta">{tile.note}</span>}</div>;
});

const Pick = memo(function Pick({ by, onPick }) {
  const offline = Boolean(useStore(session).failed);
  return (
    <label className="by"><span>Split by</span><select aria-disabled={offline} disabled={offline} value={by} onChange={(event) => onPick(event.target.value)}>{SPLITS.map((each) => <option key={each} value={each}>{each}</option>)}</select></label>
  );
});

const Scores = memo(function Scores({ costs, pick = null }) {
  const table = scoreTable(costs);
  if (!table.rows.length) return null;
  return (
    <><h3 className="sh" id="costs-scores">{`Scores by ${costs.by}`}{pick}</h3><p className="cap">The pass rate leaves out errors and not applicable.</p>
      <div className="tscroll"><table className="ctbl stbl" aria-labelledby="costs-scores"><thead><tr><th scope="col">{table.dimension}</th><th scope="col">Scorer</th>{["Pass rate", "pass", "fail", "error", "not applicable"].map((label) => <th key={label} scope="col" className="r">{label}</th>)}</tr></thead>
        <tbody>{table.rows.map((row) => <tr key={`${row.name} ${row.scorer}`}><th scope="row" className="mono">{row.name}</th><td className="mono">{row.scorer}</td><td className="r c rate">{row.rate}</td><td className="r c">{row.pass}</td><td className="r c">{row.fail}</td><td className="r c">{row.error}</td><td className="r c">{row.notApplicable}</td><td className="line">{row.line}</td></tr>)}</tbody></table></div></>
  );
});

// The chart's text twin: each day of this week up to today, newest first, with what landed.
const ByDay = memo(function ByDay({ chart }) {
  return (
    <section className="csect" aria-labelledby="costs-days"><h2 id="costs-days">By day</h2>
      <table className="byday" aria-labelledby="costs-days"><thead><tr><th scope="col">Day</th><th scope="col">This week</th>{chart.first ? null : <th scope="col">Last week</th>}<th scope="col">What landed</th></tr></thead>
        <tbody>{dayRows(chart).map((row) => (
          <tr key={row.day} className={row.day === chart.picked ? "picked" : undefined}>
            <th scope="row" className="mono">{`${row.short} ${row.date}`}</th>
            <td className={row.now.unknown ? "nr" : "now"}>{cellOf(row.now)}{row.now.missing.length && !row.now.unknown ? <small>{`without ${row.now.missing.join(", ")}`}</small> : null}</td>
            {chart.first ? null : <td>{cellOf(row.before)}</td>}
            <td className="landed">{row.landed}</td>
          </tr>
        ))}</tbody></table>
    </section>
  );
});

const Split = memo(function Split({ costs, by, onPick }) {
  const table = splitTable(costs);
  const pick = <Pick by={by} onPick={onPick} />;
  // The markup before React wrote each run of text as one node: a split one kerns differently.
  const { unpriced: models, unknown } = table;
  const tail = `${models.length ? ` ${models.at(-1).tokens} tokens. Add each model to ` : ""}`;
  const unpriced = models.length || unknown
    ? <div className="note"><p><b>Not in the cost.</b>{models.length ? <>{models.map((entry, i) => <Fragment key={entry.model}>{i ? ` ${models[i - 1].tokens} tokens, ` : " Tokens with no price: "}<span className="mono">{entry.model}</span></Fragment>)}{tail}<code>prices.toml</code>{` to price them. ${unknown ? `${unknown}, so their cost is unknown.` : ""}`}</> : `  ${unknown ? `${unknown}, so their cost is unknown.` : ""}`}</p></div>
    : null;
  return (
    <><section className="sect" aria-labelledby="costs-week"><h2 className="sh" id="costs-week">This week<span className="meta">against last week</span></h2>
      <div className="stats">{costTiles(costs).map((tile) => <Stat key={tile.label} tile={tile} />)}</div>{unpriced}</section>
    <section className="sect" aria-labelledby="costs-split"><h2 className="sh" id="costs-split">{`This week by ${costs.by}`}{pick}</h2>
      {costs.split.length ? <div className="tscroll"><table className="ctbl"><thead><tr><th scope="col">{table.dimension}</th><th scope="col" className="r">Cost</th><th scope="col" className="r">Tokens</th><th scope="col">Notes</th></tr></thead>
        <tbody>{table.rows.map((row) => <tr key={row.name}><th scope="row" className="mono">{row.name}</th><td className="r">{row.cost}</td><td className="r">{row.tokens}</td><td className="n">{row.note}</td></tr>)}</tbody></table></div> : <p className="cap">No cost this week yet.</p>}<Scores costs={costs} /></section></>
  );
});

const PARTS = [["working", "Working"], ["person", "Waiting on you"], ["world", "Waiting on the world"], ["queued", "Queued"]];

const TaskBar = memo(function TaskBar({ task }) {
  const shown = task.parts.filter((part) => part.fraction > 0);
  const starts = shown.map((_, i) => shown.slice(0, i).reduce((sum, part) => sum + part.fraction, 0));
  return (
    <svg className="tbar" width="100%" height="12" role="img" aria-label={task.text}>
      {shown.map((part, i) => <rect key={part.part} className={`p-${part.part}`} x={`${starts[i] * 100}%`} y="0.5" width={`${part.fraction * 100}%`} height="11"><title>{`${part.label}: ${part.value}`}</title></rect>)}
      {/* A 2 px line of the page ground between parts keeps them apart in every encoding. */}
      {starts.slice(1).map((edge) => <line key={edge} className="gap" x1={`${edge * 100}%`} x2={`${edge * 100}%`} y1="0" y2="12" />)}</svg>
  );
});

const Attention = memo(function Attention({ report }) {
  if (!report.acts && !report.tasks.length && !report.waits.acted && !report.waits.open) {
    return <section className="sect" aria-labelledby="attention-head"><h2 className="sh" id="attention-head">Your attention<span className="meta">this week</span></h2><p className="empty">No attention counted this week. Your answers, dismissals and snoozes on asks count here, and each task&apos;s time once it runs.</p></section>;
  }
  const view = attentionView(report);
  const { headline } = view;
  return (
    <><section className="sect" aria-labelledby="attention-head"><h2 className="sh" id="attention-head">Your attention<span className="meta">this week, on every machine</span></h2>
      <div className="headline"><span className="val num">{headline.value}</span><span className="w">{headline.label}<span>{headline.note}</span></span></div>
      <div className="stats">{view.waits.map((tile) => <Stat key={tile.label} tile={tile} />)}</div></section>
    <section className="sect" aria-labelledby="attention-tasks"><h2 className="sh" id="attention-tasks">Where each task&apos;s time went</h2>
      <ul className="legend">{PARTS.map(([part, label]) => <li key={part}><svg width="18" height="10" aria-hidden="true"><rect className={`p-${part}`} x="0.5" y="0.5" width="17" height="9" rx="2" /></svg>{label}</li>)}</ul>
      <ol className="tsplit">{view.tasks.map((task) => <li key={task.id}><p><a className="mono" href={`/tasks/${task.id}`} title={`task ${task.id}`}>{taskLabel(task.key)}</a><span>{task.workflow}</span><span className="sp" /><span className="num">{task.wall}</span></p><TaskBar task={task} /></li>)}</ol></section>
    <svg width="0" height="0" className="defs" aria-hidden="true"><defs><pattern id="stripe-wait" width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect className="stripe" width="3" height="6" /></pattern></defs></svg></>
  );
});

/**
 * Machine coverage (DESIGN.md, History): the runners, and the one whose costs of this week have not
 * reached this machine, named once. On Costs it picks the machine; on the Feed it says what reaches here.
 */
export const Coverage = memo(function Coverage({ machine = null, feed = false, compact = false, foot = null }) {
  const { data } = useCosts("workflow", null);
  const runners = data ? coverage(data) : [];
  if (!runners.length) return foot && !compact ? <section className="coverage" aria-label="Machine coverage"><p className="cap">{foot}</p></section> : null;
  const away = runners.filter((runner) => runner.away);
  const offline = away.map((runner) => (
    <p key={runner.name} className="offline"><Icon name="unplug" size="s15" /><span><b>{`${runner.name} is offline`}</b>{runner.lastSeen ? `, last seen ${ago(runner.lastSeen)}` : ", never seen"}</span></p>
  ));
  const options = [["", "Every machine"], ...runners.map((runner) => [runner.name, runner.name])];
  return (
    <section className="coverage" aria-labelledby="coverage-head"><h2 id="coverage-head" className={compact ? "sr" : undefined}>Machine coverage</h2>
      {feed ? null : <Segmented className="seg ctabs" options={options} value={machine ?? ""} label="Machine" onPick={(name) => replace(costsHref(name || null))} />}
      {compact && !feed ? null : offline}
      {compact ? null : <p className="cap">{feed ? foot : `${weekSpan(data)}, on ${machine ?? "every machine"}. A machine's days fill in once its costs reach this one.`}</p>}
    </section>
  );
});

const Shares = memo(function Shares({ costs }) {
  const rows = shares(costs);
  return (
    <section className="csect" aria-labelledby="costs-shares"><h2 id="costs-shares">By workflow</h2>
      {rows.length ? <ul className="shares">{rows.map((row) => <li key={row.name}><b className="mono">{row.name}</b><span className="num">{row.cost}</span><small className="num">{row.percent}</small><Meter share={row.share} label={row.name} text={`${row.percent} of this week's priced cost`} /></li>)}</ul> : <p className="cap">No priced cost this week yet.</p>}
    </section>
  );
});

const Costliest = memo(function Costliest({ costs }) {
  if (!costs) return null;
  const { tasks, rest } = costliest(costs);
  return (
    <section className="csect" aria-labelledby="costs-dear"><h2 id="costs-dear">Costliest tasks</h2>
      {tasks.length ? <ol className="dear">{tasks.map((task) => (
        <li key={task.key}><a href={taskHref(null, task.key, null)}><span className="mono">{taskLabel(task.key)}</span><span className="t">{task.title ?? taskLabel(task.key)}</span><b className="num">{task.cost}</b></a></li>
      ))}</ol> : <p className="cap">No task has a cost this week yet.</p>}
      {rest ? <p className="cap">{rest}</p> : null}
    </section>
  );
});

const Week = memo(function Week({ costs, machine }) {
  const [day, setDay] = useState(null);
  const chart = weekChart(costs, day);
  const head = weekHead(costs, machine);
  return (
    <>
      <div className="chead"><b className="ctotal num">{head.total}</b><p>{head.line}</p>{head.gap ? <p className={`cgap${head.short ? " short" : ""}`}>{head.short ? <Icon name="unplug" size="s15" /> : null}{head.gap}</p> : null}</div>
      <WeekChart chart={chart} onPick={setDay} />
      <ByDay chart={chart} />
    </>
  );
});

/**
 * History's Costs tab (DESIGN.md, Costs panel) on `machine`, or on every machine. `wide` puts
 * Machine coverage, By workflow and Costliest tasks in a column beside the week. `attention` opens
 * the tab at Your attention, as `?lens=attention` did.
 */
export const CostsTab = memo(function CostsTab({ machine = null, wide, compact = false, attention: atAttention = false }) {
  const [by, setBy] = useState(picked);
  const week = useCosts("workflow", machine);
  const split = useCosts(by, machine);
  const tasks = useCosts("task", machine);
  const attention = useAttention();
  const { failed } = useStore(session);
  const now = useMinute() * 60000;
  const cache = useQueryClient();
  const pickBy = (value) => setBy((picked = value));
  const error = week.error ?? attention.error;
  const costsAt = week.data && cache.getQueryState(costsRead("workflow", machine).queryKey)?.dataUpdatedAt;
  const ready = Boolean(week.data && attention.data);
  const updated = ready ? Math.min(costsAt, attention.dataUpdatedAt) : null;
  useEffect(() => {
    if (atAttention && ready) document.getElementById("attention-head")?.scrollIntoView({ block: "start" });
  }, [atAttention, ready]);
  const retry = () => {
    week.refetch();
    attention.refetch();
  };
  const read = ready && new Date(updated).toISOString();
  const notes = ready ? <>
    {error ? <p className="note warn" role="alert"><Icon name="circle-x" size="s15" /><span>{`Could not load costs: ${failureWords(error)}. Check that the daemon runs on its runner, then retry.`}</span><button type="button" className="ghost" onClick={retry}>Retry</button></p> : null}
    {failed || error || now - updated > 60000 ? <p className="note asof"><span>Costs as read <Time iso={read} text={date(read)} />.</span></p> : null}
  </> : null;
  if (!ready) return <div data-costs="">{compact ? <Coverage machine={machine} compact /> : null}<PageState what="costs" error={error} shape="costs" onRetry={retry} /></div>;
  const costs = week.data;
  const empty = !costs.days.length && !costs.split.length;
  const main = empty
    ? <p className="empty">No cost in the last two weeks. Costs appear once a model step records its tokens. Price each model in <code>prices.toml</code> in the factory folder.</p>
    : <Week costs={costs} machine={machine} />;
  const side = <><Shares costs={costs} /><Costliest costs={tasks.data} /></>;
  const kept = <><Split costs={split.data ?? costs} by={by} onPick={pickBy} /><Attention report={attention.data} /></>;
  if (wide) {
    return (
      <div data-costs="">{notes}
        <div className="cgrid"><div className="cmain">{main}{kept}</div><aside className="caside" aria-label="Machines and shares"><Coverage machine={machine} />{empty ? null : side}</aside></div>
      </div>
    );
  }
  return <div data-costs="" className="cstack">{notes}<Coverage machine={machine} compact={compact} />{main}{empty ? null : side}{kept}</div>;
});
