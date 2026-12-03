#!/usr/bin/env python3
"""Measure a native_load window with Xcode's Metal System Trace. Emit JSON lines."""
import argparse
import datetime
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from xml.etree import ElementTree as ET


def xctrace(*args):
    subprocess.run(["xcrun", "xctrace", *args], check=True, stdout=sys.stderr)


def target_rows(trace, schema, pid):
    xml = trace.parent / f"{schema}.xml"
    xctrace("export", "--input", trace, "--xpath",
            f'/trace-toc/run[@number="1"]/data/table[@schema="{schema}"]', "--output", xml)
    node = ET.parse(xml).find(".//node")
    keys = [col.findtext("mnemonic") for col in node.findall("schema/col")]
    # xctrace interns values, including PIDs inside interned process nodes.
    ids = {e.get("id"): e for e in node.iter() if "id" in e.attrib}
    resolve = lambda e: ids[e.attrib["ref"]] if "ref" in e.attrib else e
    for row in node.iterfind("row"):
        cells = dict(zip(keys, map(resolve, row)))
        proc = cells["process"].find("pid")
        if proc is not None and resolve(proc).text == pid:
            yield cells


def busy_ns(spans, start, end):
    """Union hardware execution intervals; vertex and fragment work can overlap."""
    total = 0
    covered = start
    for a, b in spans:
        if a >= end:
            break
        a, b = max(a, covered), min(b, end)
        if a < b:
            total += b - a
            covered = b
    return total


def measure(binary, mode, work):
    trace = work / "metal.trace"
    log = work / "samples.jsonl"
    xctrace("record", "--template", "Metal System Trace", "--output", trace,
            "--target-stdout", log, "--time-limit", "30s", "--launch", "--", binary, mode)
    toc = work / "toc.xml"
    xctrace("export", "--input", trace, "--toc", "--output", toc)
    info = ET.parse(toc).find(".//run/info")
    target = info.find("target/process")
    assert target.get("return-exit-status") == "0", "native workload did not exit cleanly"
    pid = target.attrib["pid"]
    origin = datetime.datetime.fromisoformat(info.findtext("summary/start-date"))
    origin_ns = round(origin.timestamp() * 1e9)
    spans = []
    for row in target_rows(trace, "metal-gpu-intervals", pid):
        if row["state"].text == "Active" and row["event-depth"].text == "0":
            a = int(row["start"].text)
            spans.append((a, a + int(row["duration"].text)))
    spans.sort()
    submissions = [int(row["start"].text) for row in
                   target_rows(trace, "metal-application-command-buffer-submissions", pid)]
    if not spans or not submissions:
        raise RuntimeError("No target Metal execution/submissions, including warm-up; GPU result unavailable")
    meta, *samples = [json.loads(s) for s in log.read_text().splitlines() if s.startswith("{")]
    assert meta["mode"] == mode and len(samples) == 3, "incomplete workload samples"
    for sample in samples:
        start = sample["start_unix_ns"] - origin_ns
        length = round(sample["seconds"] * 1e9)
        end = start + length
        assert 0 <= start < end <= (float(info.findtext("summary/duration")) + .002) * 1e9
        active = busy_ns(spans, start, end)
        n = sum(start <= t < end for t in submissions)
        print(json.dumps({**meta, **sample, "gpu_active_ns": active, "submissions": n,
                          "cpu_pct_one_core": 100 * sample["cpu_seconds"] / sample["seconds"],
                          "gpu_active_ms_per_s": 1000 * active / length,
                          "submissions_per_s": n / sample["seconds"]}), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/perf/examples/native_load"))
    parser.add_argument("modes", nargs="+", choices=["idle", "chat", "emoji", "dashboard-chat", "dashboard-emoji"])
    args = parser.parse_args()
    for mode in args.modes:
        # Metal traces can include activity from other processes. Only export
        # measurements for the launched PID; do not retain the system trace.
        with tempfile.TemporaryDirectory() as tmp:
            measure(args.binary.resolve(strict=True), mode, Path(tmp))
