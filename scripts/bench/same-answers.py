"""Whether two builds answered each read of the speed benchmark's seed the same.

Usage: python3 scripts/bench/same-answers.py BEFORE AFTER [--drop PATH:FIELD ...]

BEFORE and AFTER are folders that `SPEED_DUMP` filled, each from one run of the `speed` test in
crates/priory/tests/speed.rs on its own build. It compares the answers file by file and prints
each JSON path that differs, then exits 1 on a difference. `--drop PATH:FIELD` names a field that
AFTER leaves out on purpose, such as `api_desk:items.*.generation`: BEFORE's copy loses it first.
"""
import argparse, json, os, sys


def dropped(value, steps):
    """`value` without the field that `steps`, a path with `*` for every element, names."""
    if not steps:
        return value
    step, rest = steps[0], steps[1:]
    if step == "*" and isinstance(value, list):
        return [dropped(item, rest) for item in value]
    if isinstance(value, dict) and step in value:
        if not rest:
            return {key: item for key, item in value.items() if key != step}
        return {**value, step: dropped(value[step], rest)}
    return value


def differences(before, after, path=""):
    if type(before) is not type(after):
        yield path or "."
    elif isinstance(before, dict):
        for key in sorted(before.keys() | after.keys()):
            if key not in before or key not in after:
                yield f"{path}.{key}"
            else:
                yield from differences(before[key], after[key], f"{path}.{key}")
    elif isinstance(before, list):
        if len(before) != len(after):
            yield f"{path} has {len(before)} items, then {len(after)}"
        for index, (one, other) in enumerate(zip(before, after)):
            yield from differences(one, other, f"{path}[{index}]")
    elif before != after:
        yield path or "."


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("before")
    parser.add_argument("after")
    parser.add_argument("--drop", action="append", default=[], metavar="PATH:FIELD")
    options = parser.parse_args()
    drops = {}
    for drop in options.drop:
        name, field = drop.split(":", 1)
        drops.setdefault(name, []).append(field.split("."))
    names = sorted(set(os.listdir(options.before)) | set(os.listdir(options.after)))
    found = 0
    for name in names:
        try:
            with open(os.path.join(options.before, name)) as file:
                before = json.load(file)
            with open(os.path.join(options.after, name)) as file:
                after = json.load(file)
        except FileNotFoundError:
            print(f"{name}: only in one folder")
            found += 1
            continue
        for steps in drops.get(name.removesuffix(".json"), []):
            before = dropped(before, steps)
        paths = list(differences(before, after))
        for path in paths[:20]:
            print(f"{name}: {path}")
        found += len(paths)
        if not paths:
            print(f"{name}: same")
    sys.exit(1 if found else 0)


if __name__ == "__main__":
    main()
