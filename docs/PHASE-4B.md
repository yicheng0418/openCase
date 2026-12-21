# Phase 4B — Challenger Engine 与合理核实复核

2026-12-21。Phase 4A CI 已成功（95 Rust + 6 Python + 1 跨语言管道）。本轮新增8 Rust、7 Python、1 跨语言管道，累计103 Rust、13 Python、2跨语言管道；结果以本轮 CI 为准。

## 反向求证规划
Python challenger.plan 复用严格校验的 Graph v1 数据包，生成最多12项固定模板任务，包含当前案件代际/revision、事项ID、优先级及相关证据ID；不发起搜索、不生成责任认定、不自动接受材料。已接受反证优先，其次待审反证、共同来源追溯、来源不足核查、独立性核实、范围与时间核对、主动寻找反证、回应与更正核查。优先级是工程调度顺序，不是真实性、危害或概率评分。即使现有支持材料全部一致，也生成反证查找任务；空图不代表没有事实或已结案。

## Rust 人工复核
challenge::submit 只接受明确人工确认、有限长度的合成事项/范围/备注及合法 YYYY-MM-DD 日期，支持 RecordSearch 和 Reassess 两类。检索无结果、不可访问或发现材料但仅记录搜索均不改变状态。人工独立审查新材料并决定重新核验（MaterialFound + 明确原因）时，Reassess 在一个事务内将事项置 Unknown、清理验收依据及 RDVP、必要时重开案件并记录复核，失败整体回滚。重新核验不等于反证已经接受或旧结论被证明错误。审计操作类别仍为 review，不保留历史内容副本；目前不能仅凭审计元数据区分两类复核。

Store::apply_checked 在同一个写事务中核对案件 generation 与 revision，避免删除重建后旧复核结果误写。旧 apply/delete_case 仍保留 revision-only 兼容接口，不能宣称所有写入口已解决 ABA。Challenge 的布尔确认是应用声明而非认证，低层命令仍可被可信本地调用者直接调用。未建立任务持久化队列、任务逐项完成凭证或来源区间绑定；此次仅实现复核建议与显式复核事务。未改变既有反证验收/撤回规则，待审反证只提示人工处理；尚未设置强制阻断所有结案的策略。旧证据方向仍是全局字段，未解决每事项方向、时间范围、反证局部排除、历史快照修复及锚点删除问题。来源组件仍基于声明及选择的证据集合，可能遗漏中间依赖；不证明真正独立。

## 使用
```sh
cargo test
PYTHONPATH=python python -m unittest discover -s python/tests -p 'test_*.py'
cargo run --quiet --bin opencase-graph-demo | PYTHONPATH=python python -m opencase_ai challenge
```
Windows 可在 PowerShell 中先设 $env:PYTHONPATH="python" 再执行管道。Rust submit 暂为库 API，无自动调用链。所有测试使用合成数据，不接入实际模型或网络。

## 后续
Phase 5A 优先实现受限历史回溯、时间窗和检索覆盖、不完整检索标记及候选复核；持续完善来源依赖/反证细化。真实来源审核、合理核实的逐项证明、隐私留存及删除、网络/模型隔离、许可证和法律审查仍待完成。本模块非法律判断或调查结论。独立 AI Context Engine 分支不推进。
