import json
import unittest
from opencase_ai.history import analyze_history, DAY
from opencase_ai.graph import ProtocolError

def m(ref,event,role,t,scope="repair",incident=0):
    return dict(reference="synthetic:"+ref,event_key=event,scope_key=scope,kind="Rectification",role=role,published_at=t,incident_at=incident)
def fixture():
    return {"version":1,"from":0,"through":90*DAY-1,"quiet_seconds":30*DAY,"source_ids":["a","b"],"tags":["repair"],
        "windows":[{"window":{"from":0,"through":90*DAY-1},"cells":[
            {"source_id":"a","status":"Found","returned":3,"matched":3},
            {"source_id":"b","status":"Unavailable","returned":0,"matched":None}],"unclassified_hits":0}],
        "markers":[m("p","one","Promise",DAY),m("q","two","Promise",DAY),m("r","two","CompletionClaim",40*DAY)],
        "complete_cells":1,"total_cells":2,"remaining_requests":0,"unclassified_hits":0}
def run(p):
    return analyze_history(json.dumps(p).encode())

class HistoryTests(unittest.TestCase):
    def test_missing_followup_is_advisory_and_coverage_visible(self):
        r=run(fixture());a,b=r["candidates"]
        self.assertIn("IncompleteSearch",a["review_flags"])
        self.assertIn("NoLaterClassifiedFollowup",a["review_flags"])
        self.assertIn("QuietWithinSelectedArchive",a["review_flags"])
        self.assertNotIn("state",a)
        self.assertTrue(r["advisory_only"])
        self.assertIn("ReviewCompletionClaim",b["review_flags"])
        self.assertNotIn("NoLaterClassifiedFollowup",b["review_flags"])

    def test_scope_mismatch_does_not_resolve_or_match(self):
        p=fixture();p["markers"][2]["scope_key"]="different"
        self.assertIn("NoLaterClassifiedFollowup",run(p)["candidates"][1]["review_flags"])

    def test_equal_timestamp_and_conflicting_incident_dates(self):
        p=fixture();p["markers"][2]["published_at"]=DAY;p["markers"][2]["incident_at"]=1
        flags=run(p)["candidates"][1]["review_flags"]
        self.assertIn("AmbiguousPublicationOrder",flags)
        self.assertIn("ConflictingIncidentDates",flags)

    def test_coverage_gap_or_false_complete_count_rejected(self):
        p=fixture();p["windows"][0]["window"]["from"]=1
        with self.assertRaises(ProtocolError):run(p)
        p=fixture();p["complete_cells"]=2
        with self.assertRaises(ProtocolError):run(p)

    def test_unclassified_hits_preserve_uncertainty(self):
        p=fixture();p["markers"].pop();p["unclassified_hits"]=1;p["windows"][0]["unclassified_hits"]=1
        self.assertIn("UnclassifiedMaterial",run(p)["candidates"][0]["review_flags"])

    def test_future_reference_and_unknown_fields_rejected(self):
        p=fixture();p["markers"][0]["published_at"]=p["through"]+1
        with self.assertRaises(ProtocolError):run(p)
        p=fixture();p["markers"][0]["state"]="Resolved"
        with self.assertRaises(ProtocolError):run(p)

    def test_empty_archive_not_a_disposition(self):
        p=fixture();p["markers"]=[];p["windows"][0]["cells"][0].update(status="EmptyWithinScope",returned=0,matched=0)
        self.assertEqual(run(p)["candidates"],[])
