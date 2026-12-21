"""CI cross-language smoke check: real Rust fixture -> Python review plan."""
import json
import sys
p=json.load(sys.stdin)
assert p["advisory_only"] is True
assert p["tasks"][0]["kind"]=="ReviewPendingCounterevidence",p
assert p["tasks"][0]["evidence_ids"]==["R"],p
assert "SeekDisconfirmingMaterial" in [t["kind"] for t in p["tasks"]],p
print("Rust -> Python challenge bridge passed")
