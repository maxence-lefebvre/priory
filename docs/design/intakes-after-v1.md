# Intake sources after V1

This page explains what is left of five sources the intake took after V1: Sentry, Intercom,
CloudWatch, Honeycomb and Figma. Each section holds what a later M3 slice needs: the other events
to trigger on, how they arrive, and the vendor's limits.

Status: partly built. All five sources have a webhook route that publishes their first event:
[sentry.md](../intake/sentry.md), [honeycomb.md](../intake/honeycomb.md),
[intercom.md](../intake/intercom.md), [cloudwatch.md](../intake/cloudwatch.md) and
[figma.md](../intake/figma.md). The other events each section names, and the CloudWatch poll
option, are not built.

The vendor facts come from each vendor's public docs, read on 2026-11-20. Each section ends with
its sources. Vendors change limits, so re-read them when you start a slice.

All five sources are read-only: Priory receives or reads events and never writes to the vendor.
Event type names follow the existing style, `<source>.<object>.<past tense verb>`, such as
`linear.issue.created`.

## Sentry

**Built.** `POST /hooks/sentry` publishes `sentry.issue.created`. See
[sentry.md](../intake/sentry.md).

**Not built.** Sentry's issue webhook also sends `resolved`, `assigned`, `archived` and
`unresolved` actions, which could become `sentry.issue.resolved` and so on. They carry the same
`data.issue.id`, so they reach the task that `sentry:<issue id>` started. The Developer plan is
limited to one user, and the pricing page lists "API and third-party integrations" under the paid
Team plan, so confirm that the Developer plan can create an internal integration.

**Sources.**
[Webhooks](https://docs.sentry.io/organization/integrations/integration-platform/webhooks/),
[Issue webhooks](https://docs.sentry.io/organization/integrations/integration-platform/webhooks/issues/),
[Rate limits](https://docs.sentry.io/api/ratelimits/),
[Pricing](https://sentry.io/pricing/).

## Honeycomb

**Built.** `POST /hooks/honeycomb` publishes `honeycomb.trigger.fired` from Priory's payload
template. See [honeycomb.md](../intake/honeycomb.md).

**Not built.** A resolved Trigger could be `honeycomb.trigger.resolved`, and SLO burn alerts could
be `honeycomb.slo.burn_alert`. Honeycomb also sends anomaly detection alerts to a webhook
recipient. Each depends on the payload template: Honeycomb's standard payload's field names are not
on the pages read here. Honeycomb drops a delivery that fails with a code other than `408`, `502`,
or a `429` or `503` with `Retry-After`, without a retry. The free plan allows 2 Triggers, the Pro
plan 100 Triggers and 2 SLOs.

**Sources.**
[Send alerts to webhooks](https://docs.honeycomb.io/notify/webhooks.md),
[Webhook variables](https://docs.honeycomb.io/notify/webhooks/variables.md),
[Rate limits](https://docs.honeycomb.io/api/rate-limit.md),
[Pricing](https://www.honeycomb.io/pricing).

## Intercom

**Built.** `POST /hooks/intercom` publishes `intercom.conversation.created`. See
[intercom.md](../intake/intercom.md).

**Not built.** A customer reply could be `intercom.conversation.replied`, from the topic
`conversation.user.replied`. It needs the Read conversations permission. Fetching a conversation's
full history needs API calls: 10,000 a minute per app, and 25,000 a minute per workspace across all
apps, spread over 10-second windows. A private app shares its 10,000 across the workspace. The docs
describe no free API tier, so confirm how a workspace without a paid plan creates the app.

**Sources.**
[Webhook topics and signature](https://developers.intercom.com/docs/references/webhooks/webhook-models.md),
[Set up webhooks](https://developers.intercom.com/docs/webhooks/setting-up-webhooks.md),
[Rate limiting](https://developers.intercom.com/docs/references/rest-api/errors/rate-limiting.md).

## CloudWatch

**Built.** `POST /hooks/cloudwatch` takes alarm state changes from an EventBridge API destination
and publishes `cloudwatch.alarm.state_changed`. See [cloudwatch.md](../intake/cloudwatch.md).

**Not built: the poll.** CloudWatch guarantees delivery of alarm state change events to
EventBridge. It says nothing about the leg from EventBridge to the endpoint, which fails if Priory
is down, so a poll stays useful as the recovery path.

- `DescribeAlarmHistory` returns up to 100 records per call, newest first with `ScanBy`
  `TimestampDescending`, and allows 20 requests a second per account and region. `DescribeAlarms`
  allows 9 a second.
- The intake would use the newest record time as its stream position, as the Linear streams do
  ([linear.md](../intake/linear.md#positions-and-baselines)).
- It needs AWS credentials on every machine that runs the intake, from the standard AWS credential
  chain, which Priory should never read into its own config. No other source handles AWS
  credentials.
- A polled alarm record and an EventBridge event for one change have different ids, so a rule must
  publish them once, as [webhooks.md](../intake/webhooks.md#duplicates) does for GitHub.

**Sources.**
[Alarm events and EventBridge](https://docs.aws.amazon.com/AmazonCloudWatch/latest/monitoring/cloudwatch-and-eventbridge.html),
[DescribeAlarmHistory](https://docs.aws.amazon.com/AmazonCloudWatch/latest/APIReference/API_DescribeAlarmHistory.html),
[CloudWatch quotas](https://docs.aws.amazon.com/AmazonCloudWatch/latest/monitoring/cloudwatch_limits.html),
[API destinations](https://docs.aws.amazon.com/eventbridge/latest/userguide/eb-api-destinations.html),
[EventBridge quotas](https://docs.aws.amazon.com/eventbridge/latest/userguide/eb-quota.html),
[CloudWatch pricing](https://aws.amazon.com/cloudwatch/pricing/).

## Figma

**Built.** `POST /hooks/figma` publishes `figma.file.comment_created`. See
[figma.md](../intake/figma.md).

**Not built.** Other events are `FILE_VERSION_UPDATE` (a named version), `LIBRARY_PUBLISH` and
`DEV_MODE_STATUS_UPDATE`. Skip `FILE_UPDATE`, which fires within 30 minutes of editing inactivity in
a file: too coarse and too frequent for tasks. Subscribing to `FILE_UPDATE` also includes
`FILE_DELETE`, so check which events one webhook receives before assuming one webhook per type.
Webhook quotas are 20 per team, 5 per folder and 3 per file, and file webhooks add a plan cap: 150
(Professional), 300 (Organization), 600 (Enterprise).

**Sources.**
[Webhooks](https://developers.figma.com/docs/rest-api/webhooks),
[Webhook events](https://developers.figma.com/docs/rest-api/webhooks-events),
[Rate limits](https://developers.figma.com/docs/rest-api/rate-limits),
[Forum report](https://forum.figma.com/report-a-problem-6/rest-v2-team-webhook-file-comment-silently-stops-delivering-after-1-to-4h-status-stays-active-no-failed-attempts-logged-55036).
