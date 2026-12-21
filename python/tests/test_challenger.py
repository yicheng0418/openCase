import json
import unittest
from opencase_ai.challenger import plan
from opencase_ai.graph import ProtocolError
from test_graph import fixture

def run(p):
    return plan(json.dumps(p).encode())

class ChallengerTests(unittest.TestCase):
    def test_pending_counterevidence_prioritized_and_bound_to_cursor(self):
        p=fixture();r=run(p)
        self.assertEqual(r["cursor"],p["cursor"])
        self.assertEqual(r["tasks"][0]["kind"],"ReviewPendingCounterevidence")
        self.assertEqual(r["tasks"][0]["evidence_ids"],["R"])
        self.assertTrue(r["advisory_only"])
        self.assertTrue(all(t["requires_human_review"] for t in r["tasks"]))

    def test_accepted_counterevidence_is_first(self):
        p=fixture();p["edges"][-1]["status"]="Accepted"
        self.assertEqual(run(p)["tasks"][0]["kind"],"ResolveAcceptedCounterevidence")

    def test_dependence_and_independence_tasks_are_separate(self):
        r=run(fixture());t={x["kind"]:x for x in r["tasks"]}
        self.assertEqual(t["TraceCommonOrigin"]["evidence_ids"],["A","B","C"])
        self.assertEqual(t["ReviewIndependence"]["evidence_ids"],["A","B","C","D"])

    def test_all_support_still_requires_disconfirmation(self):
        p=fixture();p["edges"]=p["edges"][:-1]
        p["state"]="Verified";p["basis_groups"]=2
        for e in p["edges"]:e["in_basis"]=True
        kinds=[t["kind"] for t in run(p)["tasks"]]
        self.assertIn("SeekDisconfirmingMaterial",kinds)
        self.assertIn("CheckResponsesAndCorrections",kinds)
        self.assertNotIn("ReviewPendingCounterevidence",kinds)

    def test_empty_graph_generates_review_not_conclusion(self):
        p=fixture();p["edges"]=[]
        result=run(p)
        self.assertIn("CheckOriginCoverage",[t["kind"] for t in result["tasks"]])
        self.assertNotIn("state",result)

    def test_invalid_packet_never_generates_plan(self):
        p=fixture();p["edges"][0]["reference"]="https://example.com/"
        with self.assertRaises(ProtocolError):run(p)

    def test_plan_order_deterministic(self):
        p=fixture();expected=run(p);p["edges"].reverse()
        self.assertEqual(run(p),expected)
