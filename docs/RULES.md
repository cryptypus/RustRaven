# Detection rules

A rule is a YAML text that says which recorded events raise an alert. The built-in rules in [`rules/`](../rules) are complete examples. Create and change rules under Monitoring, Rules. The editor points out mistakes as you type and can test a rule on what was recorded in the last 7 days without saving any alert.

```yaml
schema: 1
id: my-rule                 # lower case, digits and dashes
name: Tool started from Downloads
description: What the rule looks for.
version: 1
severity: medium            # info, low, medium, high, critical
severity_reason: Why it has this severity.
confidence: 60              # 0 to 100
tags: [execution]           # optional
references: []              # optional web addresses
source: process_created     # the kind of event
conditions:
  all:
    - field: process.path
      operator: contains
      value: '\Downloads\'
    - not:
        field: process.parent_name
        operator: equals
        value: explorer.exe
evidence:
  include: [process.command_line]
false_positives: What harmless activity looks the same.
```

`severity_reason` and `false_positives` are required. Whoever reads the alert needs them.

## Conditions

`all`, `any` and `not` can be nested. A field condition has `field`, `operator` and `value`. A list of values holds when any of them does. Text is compared without regard to case unless `case_sensitive: true` is set.

| Operator | Holds when the field |
|---|---|
| `equals`, `not_equals`, `in` | is, is not, or is one of the values |
| `contains`, `starts_with`, `ends_with` | has the text there |
| `matches` | fits a pattern with `*` and `?`. There are no regular expressions, so no rule can stall RustRaven |
| `greater`, `less` | is a number above or below |
| `exists` | is present, or absent with `value: false` |
| `in_network` | is an address inside a network such as `10.0.0.0/8` |

## Fields

`event.id`, `event.provider`, `event.collector`, `event.severity`, `event.summary` exist on every event. The others depend on its kind: `process.*`, `file.*`, `network.*`, `dns.*`, `registry.*`, `service.*`, `log.*`, `user.*`, and `data.<name>` for the named values of a Windows log record. Open any event to see its fields and their values.

## More than one event

`count` raises an alert when enough events match within a time:

```yaml
count:
  at_least: 10
  within: 5m
  group_by: data.TargetUserName
  distinct: data.IpAddress    # optional: count different values, not events
```

`sequence` takes the place of `source` and `conditions` and needs up to 5 steps in order. `by_process: same` means one process did all of them, `child` that each step was done by a process that the one in the step before had started. [`office-child-connects-out.yaml`](../rules/office-child-connects-out.yaml) shows one.

## Limits

One rule has at most 64 KB, 200 conditions and 500 values per condition. A period is at most 24 hours. Open sequences and counts are kept in memory and start again when RustRaven does.

Changing a built-in rule keeps the original, which "Discard changes" brings back. Every saved text is kept under "Earlier versions".
