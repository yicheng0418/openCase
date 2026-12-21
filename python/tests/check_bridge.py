"""CI checks actual Rust demo output through Python's stdin interface."""
import json
import sys
p=json.load(sys.stdin)
assert p["advisory_only"] is True
assert p["declared_support_components"] == [["A","B","C"],["D"]], p
assert p["pending_refutations"] == ["R"], p
assert p["basis_group_count"] == 0, p
print("Rust -> Python graph bridge passed")
