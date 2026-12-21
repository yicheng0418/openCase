"""Strict v1 graph packet analysis. No database, network or state mutation."""
import json
import re

MAX_BYTES = 65536
MAX_EDGES = 128
TOKEN = re.compile(r"[A-Za-z0-9_.-]{1,96}\Z")
STATES = {"Unknown", "Open", "Partial", "Verified", "NotApplicable"}


class ProtocolError(ValueError):
    pass


def require(ok, message):
    if not ok:
        raise ProtocolError(message)


def fields(obj, keys):
    require(type(obj) is dict and set(obj) == set(keys.split()), "invalid fields")


def token(value):
    return isinstance(value, str) and TOKEN.fullmatch(value) is not None


def unique_json(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, "duplicate JSON key")
        result[key] = value
    return result


def groups(rows):
    """Components under equal reference OR declared origin. Not verified independence."""
    parent = list(range(len(rows)))
    refs, origins = {}, {}

    def root(i):
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    for i, row in enumerate(rows):
        for index, key in ((refs, row["reference"]), (origins, row["declared_origin"])):
            if key in index:
                parent[root(i)] = root(index[key])
            index[key] = i
    components = {}
    for i, row in enumerate(rows):
        components.setdefault(root(i), []).append(row["evidence_id"])
    return sorted(sorted(v) for v in components.values())


def analyze(raw):
    require(type(raw) is bytes and len(raw) <= MAX_BYTES, "input limit")
    try:
        packet = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_json)
    except (UnicodeError, ValueError, RecursionError) as exc:
        raise ProtocolError("invalid JSON") from exc
    fields(packet, "version cursor issue_id state min_origins edges basis_groups")
    require(type(packet["version"]) is int and packet["version"] == 1, "version")
    cur = packet["cursor"]
    fields(cur, "generation revision")
    require(isinstance(cur["generation"], str) and re.fullmatch(r"[0-9a-f]{32}", cur["generation"]) is not None, "generation")
    require(type(cur["revision"]) is int and 1 <= cur["revision"] <= 2**63-1, "revision")
    require(token(packet["issue_id"]), "issue id")
    require(isinstance(packet["state"], str) and packet["state"] in STATES, "state")
    minimum = packet["min_origins"]
    require(type(minimum) is int and 1 <= minimum <= 2**64-1, "minimum")
    edges = packet["edges"]
    require(type(edges) is list and len(edges) <= MAX_EDGES, "edge limit")
    seen = set()
    for row in edges:
        fields(row, "evidence_id reference declared_origin direction status in_basis")
        require(token(row["evidence_id"]) and token(row["declared_origin"]), "identifier")
        require(row["evidence_id"] not in seen, "duplicate evidence")
        seen.add(row["evidence_id"])
        ref = row["reference"]
        require(isinstance(ref, str) and ref.startswith("synthetic:") and token(ref[10:]), "reference")
        require(row["direction"] in ("Supports", "Refutes") and row["status"] in ("Accepted", "Pending"), "edge")
        require(type(row["in_basis"]) is bool, "basis flag")
        require(not row["in_basis"] or (row["status"] == "Accepted" and row["direction"] == "Supports"), "invalid basis")
    support = [r for r in edges if r["status"] == "Accepted" and r["direction"] == "Supports"]
    refute = sorted(r["evidence_id"] for r in edges if r["status"] == "Accepted" and r["direction"] == "Refutes")
    pending_refute = sorted(r["evidence_id"] for r in edges if r["status"] == "Pending" and r["direction"] == "Refutes")
    basis = groups([r for r in support if r["in_basis"]])
    require(type(packet["basis_groups"]) is int and packet["basis_groups"] == len(basis), "basis disagreement")
    if packet["state"] == "Verified":
        require(len(basis) >= minimum and not refute, "inconsistent verified state")
    else:
        require(not basis, "basis on unverified issue")
    components = groups(support)
    flags = []
    if len(components) < minimum:
        flags.append("DeclaredGroupShortfall")
    if refute:
        flags.append("AcceptedCounterevidence")
    if pending_refute:
        flags.append("ReviewPendingCounterevidence")
    if len(components) < len(support):
        flags.append("DependentSources")
    return {"version": 1, "cursor": cur, "issue_id": packet["issue_id"],
            "support_count": len(support), "declared_support_components": components,
            "basis_group_count": len(basis), "accepted_refutations": refute,
            "pending_refutations": pending_refute, "review_flags": flags,
            "advisory_only": True}
