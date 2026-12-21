import json
import sys
p=json.load(sys.stdin)
assert p["advisory_only"] is True
assert (p["complete_cells"],p["total_cells"]) == (3,6),p
a,b=p["candidates"]
assert "NoLaterClassifiedFollowup" in a["review_flags"],p
assert "ReviewCompletionClaim" in b["review_flags"],p
assert all("IncompleteSearch" in c["review_flags"] for c in p["candidates"]),p
print("Rust -> Python historical review bridge passed")
