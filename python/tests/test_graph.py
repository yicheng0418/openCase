import copy
import json
import unittest
from opencase_ai.graph import analyze, ProtocolError, MAX_BYTES

def edge(i, ref, group, direction="Supports", status="Accepted", basis=False):
    return dict(evidence_id=i, reference="synthetic:"+ref, declared_origin=group,
                direction=direction, status=status, in_basis=basis)

def fixture():
    return dict(version=1, cursor=dict(generation="a"*32, revision=7), issue_id="I",
                state="Unknown", min_origins=2, basis_groups=0,
                edges=[edge("A","same","g1"),edge("B","same","g2"),edge("C","other","g2"),
                       edge("D","independent","g3"),edge("R","counter","g4","Refutes","Pending")])

def run(p):
    return analyze(json.dumps(p).encode())

class GraphTests(unittest.TestCase):
    def test_transitive_components(self):
        result=run(fixture())
        self.assertEqual(result["declared_support_components"], [["A","B","C"],["D"]])
        self.assertEqual(result["support_count"],4)
        self.assertIn("DependentSources",result["review_flags"])
        self.assertTrue(result["advisory_only"])

    def test_pending_and_accepted_refutation_differ(self):
        p=fixture()
        self.assertEqual(run(p)["pending_refutations"],["R"])
        p["edges"][-1]["status"]="Accepted"
        self.assertIn("AcceptedCounterevidence",run(p)["review_flags"])

    def test_verified_basis_agrees_with_rust_count(self):
        p=fixture();p["state"]="Verified";p["basis_groups"]=2
        for i in (0,1,2,3):p["edges"][i]["in_basis"]=True
        self.assertEqual(run(p)["basis_group_count"],2)
        p["basis_groups"]=3
        with self.assertRaises(ProtocolError):run(p)

    def test_unsafe_or_duplicate_rows_rejected(self):
        for change in ("duplicate","real_ref","extra","withdrawn"):
            p=fixture()
            if change=="duplicate":p["edges"].append(copy.deepcopy(p["edges"][0]))
            elif change=="real_ref":p["edges"][0]["reference"]="https://example.com/"
            elif change=="extra":p["edges"][0]["body"]="not allowed"
            else:p["edges"][0]["status"]="Withdrawn"
            with self.assertRaises(ProtocolError):run(p)

    def test_bad_wire_rejected(self):
        for raw in (b'{"version":1,"version":1}',b'x'*(MAX_BYTES+1),b'\xff'):
            with self.assertRaises(ProtocolError):analyze(raw)

    def test_empty_graph_not_complete(self):
        p=fixture();p["edges"]=[]
        result=run(p)
        self.assertIn("DeclaredGroupShortfall",result["review_flags"])
        self.assertEqual(result["declared_support_components"],[])

if __name__=="__main__":unittest.main()
