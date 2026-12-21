"""Generate bounded, deterministic review tasks from a checked graph packet.

No truth scores, search execution, state updates, or assertion of missing evidence.
"""
from .graph import analyze, require

MAX_TASKS = 12

# Fixed task descriptions; no arbitrary model-generated queries or executable text.
QUESTIONS = {
    "ResolveAcceptedCounterevidence": "核实已接受反证与当前验收条件是否存在实质矛盾；检查范围、时间和更正。",
    "ReviewPendingCounterevidence": "复核待审反证的来源、原文、适用范围和有效时间。",
    "TraceCommonOrigin": "追溯原始出处，检查转载及来源组是否存在共同依赖。",
    "CheckOriginCoverage": "在授权范围内补充来源核查；不足不代表事件未完成。",
    "CheckScopeAndTime": "确认支持材料针对相同事件、义务范围及有效时间，排除口径差异。",
    "SeekDisconfirmingMaterial": "在授权来源中寻找可能推翻当前结论的材料，包括更正与后续进展。",
    "CheckResponsesAndCorrections": "复核相关方回应、正式更正及后续处理材料，记录检索盲区。",
    "ReviewIndependence": "核实不同声明来源组件是否确有独立出处，不能仅凭分组判定独立。",
}


def plan(raw):
    graph = analyze(raw)
    tasks = []

    def add(kind, priority, refs=()):
        tasks.append({"kind": kind, "priority": priority, "evidence_ids": sorted(set(refs)),
                      "question": QUESTIONS[kind], "requires_human_review": True})

    if graph["accepted_refutations"]:
        add("ResolveAcceptedCounterevidence", 1, graph["accepted_refutations"])
    if graph["pending_refutations"]:
        add("ReviewPendingCounterevidence", 2, graph["pending_refutations"])
    components = graph["declared_support_components"]
    dependent = [e for component in components if len(component) > 1 for e in component]
    if dependent:
        add("TraceCommonOrigin", 3, dependent)
    if "DeclaredGroupShortfall" in graph["review_flags"]:
        add("CheckOriginCoverage", 4)
    support = [e for component in components for e in component]
    if len(components) > 1:
        add("ReviewIndependence", 5, support)
    # These are search/review objectives, not claims that any material is missing.
    # Retain them even when all known evidence agrees and there is no counterevidence.
    add("CheckScopeAndTime", 6, support)
    add("SeekDisconfirmingMaterial", 7)
    add("CheckResponsesAndCorrections", 8)
    require(len(tasks) <= MAX_TASKS, "task limit")
    return {"version": 1, "cursor": graph["cursor"], "issue_id": graph["issue_id"],
            "advisory_only": True, "tasks": tasks}
