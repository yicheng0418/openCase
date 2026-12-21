"""Historical candidate review, not a disposition or public attention classifier."""
import json
import re
from .graph import require, fields, unique_json, ProtocolError

MAX_BYTES = 256 * 1024
DAY = 86400
MAX_RANGE = 5 * 366 * DAY
TOKEN = re.compile(r"[A-Za-z0-9_.-]{1,64}\Z")
REF = re.compile(r"synthetic:[A-Za-z0-9_.-]{1,96}\Z")
OK = ("Found", "EmptyWithinScope")
FAILED = ("AccessDenied", "AccessUnknown", "Unavailable", "RateLimited", "Cooldown", "BudgetExhausted")
KINDS = ("InvestigationResult", "Rectification", "Compensation", "Recall", "Acceptance")
ROLES = ("Promise", "ProgressClaim", "CompletionClaim", "Correction")

def integer(v, low=0, high=2**64-1):
    return type(v) is int and low <= v <= high

def token(v, pattern=TOKEN):
    return isinstance(v, str) and pattern.fullmatch(v) is not None

def analyze_history(raw):
    require(type(raw) is bytes and len(raw) <= MAX_BYTES, "input limit")
    try:
        p = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_json)
    except (UnicodeError, ValueError, RecursionError) as exc:
        raise ProtocolError("invalid history JSON") from exc
    fields(p, "version from through quiet_seconds source_ids tags windows markers complete_cells total_cells remaining_requests unclassified_hits")
    require(type(p["version"]) is int and p["version"] == 1, "version")
    start, end, quiet = p["from"], p["through"], p["quiet_seconds"]
    require(integer(start) and integer(end) and 0 <= end-start < MAX_RANGE and integer(quiet, DAY, MAX_RANGE), "range")
    ids, tags = p["source_ids"], p["tags"]
    require(type(ids) is list and 1 <= len(ids) <= 8 and all(token(x) for x in ids) and len(set(ids)) == len(ids), "sources")
    require(type(tags) is list and 1 <= len(tags) <= 16 and all(token(x) for x in tags) and len(set(tags)) == len(tags), "tags")
    windows = p["windows"]
    require(type(windows) is list and 1 <= len(windows) <= 64, "windows")
    expected, complete, total, unknown, hits = start, 0, 0, 0, 0
    for w in windows:
        fields(w, "window cells unclassified_hits")
        fields(w["window"], "from through")
        a, b = w["window"]["from"], w["window"]["through"]
        require(integer(a) and integer(b) and a == expected and a <= b <= end, "window continuity")
        expected = b + 1
        require(type(w["cells"]) is list and len(w["cells"]) == len(ids), "cells")
        seen, n = set(), 0
        for c in w["cells"]:
            fields(c, "source_id status returned matched")
            require(token(c["source_id"]) and c["source_id"] in ids and c["source_id"] not in seen, "cell source")
            seen.add(c["source_id"])
            r, m, status = c["returned"], c["matched"], c["status"]
            require(integer(r, 0, 16), "returned")
            if status == "Found":
                require(integer(m, 1, 16) and m == r, "found counts")
            elif status == "EmptyWithinScope":
                require(type(m) is int and m == 0 and r == 0, "empty counts")
            elif status == "Truncated":
                require(integer(m, 1, 1000) and 0 < r < m, "truncated counts")
            else:
                require(status in FAILED and r == 0 and m is None, "failed counts")
            complete += status in OK
            total += 1
            n += r
        require(integer(w["unclassified_hits"], 0, n), "unclassified")
        unknown += w["unclassified_hits"]
        hits += n
    require(expected == end+1 and type(p["complete_cells"]) is int and p["complete_cells"] == complete
            and type(p["total_cells"]) is int and p["total_cells"] == total
            and type(p["unclassified_hits"]) is int and p["unclassified_hits"] == unknown
            and integer(p["remaining_requests"], 0, 1000), "coverage totals")
    markers = p["markers"]
    require(type(markers) is list and len(markers) <= min(512, hits-unknown), "markers")
    seen, groups = set(), {}
    for m in markers:
        fields(m, "reference event_key scope_key kind role published_at incident_at")
        require(token(m["reference"], REF) and m["reference"] not in seen
                and token(m["event_key"]) and token(m["scope_key"]), "marker identity")
        seen.add(m["reference"])
        require(m["kind"] in KINDS and m["role"] in ROLES and integer(m["published_at"], start, end), "marker type")
        require(m["incident_at"] is None or integer(m["incident_at"], 0, m["published_at"]), "incident time")
        groups.setdefault((m["event_key"], m["scope_key"], m["kind"]), []).append(m)
    candidates = []
    for key, rows in sorted(groups.items()):
        promises = [m for m in rows if m["role"] == "Promise"]
        if not promises:
            continue
        first = min(m["published_at"] for m in promises)
        last = max(m["published_at"] for m in rows)
        later = [m for m in rows if m["published_at"] > first and m["role"] != "Promise"]
        equal = [m for m in rows if m["published_at"] == first and m["role"] != "Promise"]
        incident_times = {m["incident_at"] for m in rows if m["incident_at"] is not None}
        flags = []
        if complete != total:
            flags.append("IncompleteSearch")
        if unknown:
            flags.append("UnclassifiedMaterial")
        if len(incident_times) > 1:
            flags.append("ConflictingIncidentDates")
        if equal:
            flags.append("AmbiguousPublicationOrder")
        if any(m["role"] == "CompletionClaim" for m in later):
            flags.append("ReviewCompletionClaim")
        if any(m["role"] == "Correction" for m in later):
            flags.append("ReviewCorrection")
        if not later:
            flags.append("NoLaterClassifiedFollowup")
        if end-last >= quiet:
            flags.append("QuietWithinSelectedArchive")
        candidates.append({"event_key": key[0], "scope_key": key[1], "kind": key[2],
                           "first_promise_publication": first, "last_matched_publication": last,
                           "promise_references": sorted(m["reference"] for m in promises),
                           "followup_references": sorted(m["reference"] for m in later),
                           "review_flags": flags, "requires_human_review": True})
    return {"version": 1, "from": start, "through": end, "complete_cells": complete,
            "total_cells": total, "unclassified_hits": unknown,
            "candidates": candidates, "advisory_only": True}
