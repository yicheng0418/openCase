# Phase 5A — Historical Backtracking Engine

日期：2026-12-21。Phase 4B CI 已通过（103 Rust、13 Python、2 管道）。本轮新增 8 Rust、7 Python、1 管道；累计111 Rust、20 Python、3 管道，实际结果以 CI 为准。

## Rust 回溯
复用离线 Session；UTC Unix 秒闭区间，固定秒数时间窗，按时间升序扫描，不重复边界。跨度最多5×366天、最多64窗、8个明确来源、每源每窗最多16条、512条声明标记、输出256 KiB。共享既有请求预算及冷却；不重置会话、不等待或绕过限流。记录每个来源×时间窗的检索状态、匹配/返回数量、未分类命中数及预算。Found/EmptyWithinScope 仅计入本次离线范围完整查询单元；拒绝、失败、冷却、预算耗尽和截断均不计完整。覆盖单元比例不是全网信息覆盖率，也不代表档案完整性。

用户声明合成材料引用、事件键、义务范围、类别、材料角色（承诺/进展声明/完成声明/更正）、发布时间和可选事件发生时间；只有实际检索命中的引用进入报告，发布时间与 adapter 匹配，否则拒绝。相同引用跨源去重；不同时间的相同引用冲突。未分类命中保留数量，不能被视为无后续材料。声明非核验事实。当前单份材料只能有一个 marker，不支持多事项抽取或指纹绑定；与既有 content/identity 的正式候选提升尚未联动。所有扫描在内存中；失败后已消耗预算不回退。

## Python 候选分析
严格检查 JSON、窗口连续、覆盖总数、来源唯一、角色/时间/范围。按 (event_key, scope_key, kind) 关联，仅对有承诺标记的组生成复核候选。早于或等于首承诺发布时间的材料不视为明确后续；同时间标记提示排序不确定；不同事件时间声明提示冲突。完成声明不等于完成。长时间无匹配材料仅标记 QuietWithinSelectedArchive（相对扫描结束时间），不是公众关注度、更不是未解决证据；没有后续分类材料标记 NoLaterClassifiedFollowup，存在未分类命中或覆盖不足须显式展示。候选不排序事件严重度，不自动创建或更新案件，不推断故意隐瞒。Python 对包结构/统计做复算，不认证来源，可信 Rust 生成端仍是前提。

## 使用
```sh
cargo test
PYTHONPATH=python python -m unittest discover -s python/tests -p 'test_*.py'
cargo run --quiet --bin opencase-history-demo | PYTHONPATH=python python -m opencase_ai history
```
演示3时间窗、2来源；其中一个来源不可用，覆盖3/6；两个合成承诺组分别无已分类后续及有完成声明。所有样本虚构。未执行真实网络请求、实际模型或法律审查。

## 下一步
Phase 5B：回溯批次持久化及可恢复的补查计划、候选与已核实事件关联、人工确认后进入既有 Workspace.promote。再进入 Phase 6 持续复核及 Phase 7 看板。真实来源授权、材料指纹、留存/单项删除、权限隔离、正式许可证仍待完成。独立 AI Context Engine 研究分支保持冻结。
