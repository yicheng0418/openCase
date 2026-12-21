# Phase 5B — 历史批次持久化、补查及候选联动

日期：2026-12-21。Phase 5A CI 成功（111 Rust、20 Python、3管道）。本轮新增9 Rust 测试，累计120 Rust、20 Python、3管道；以实际 CI 为准。

## 设计
SQLite schema 4 增加 history_batch，复用同一 Store。最多32批、单批4 MiB、最多512个计划单元（继承64窗×8来源），固定7天留存期（工程默认，不是法定期限）。每批独立 generation/revision，创建、逐单元 step、删除使用事务；恢复时校验快照及覆盖结构。无原文、无个人档案，只允许合成引用、标记和检索元数据。过期批次不读；显式 purge_expired 或按游标 delete 清理；不自动延长期限。数据库仍为明文，物理擦除与备份不保证。过期未清理批次仍占配额。

## 恢复与补查
Task 的 None 表示未执行，不伪装为无结果。Unavailable、RateLimited、Cooldown、BudgetExhausted 可由调用者明确补查；Found/EmptyWithinScope 不重复执行；AccessDenied/AccessUnknown 不补查，Truncated 需另行缩小范围重新规划。每次只执行一个指定单元，使用调用者现有 Session 的预算和冷却，不等待、不自动轮询、不替换授权。数据库失败不退还已消耗的内存预算。新会话预算和源配置由调用者重建，尚无持久化跨会话限流或来源配置指纹；合并结果可能来自不同合成档案版本，不得当作单一档案时点快照。重复引用标记冲突时拒绝保存。

每个单元都有一次观察后才可生成兼容 Phase 5A 的 Report，失败单元依然明确显示；remaining_requests=0 表示报告不携带可用会话预算。未尝试单元不进入报告。Python 分析协议不变。原型未保存每个单元的真实来源时间或授权证明，不接入真实网络。

## 候选关联
review_candidate 检查当前批次游标、明确人工确认、检索命中的 Promise 引用及 event/scope/kind 一致，返回重新解析的 Candidate 和范围；仍需使用 Workspace.stage/promote 和当前案件游标。旧历史 Marker 不带原文指纹，因此无法验证历史时点文本与重新解析文本完全相同；人工必须重新读取、比对来源。批次核查和案件提升是两个明确步骤，不是跨批次/案件原子事务；不保存提升凭证或自动建立事件。删除批次不删除已经独立确认的案件来源锚点。候选只生成 Unknown，不验证事实。布尔确认不是身份认证。仍需补齐原文时点绑定、跨批次重复检测及个别锚点删除。

## 验收
cargo test；cargo test --features network-preview；既有 Python 与管道 CI 继续运行。9项新增测试覆盖序列化计划验证、过期清理、未尝试与失败、恢复、补查、拒绝重试、游标、重建、人工候选提升以及错误回滚。仅合成测试，无实际模型或真实来源。

## 下一步
Phase 6A：本地持久化复核任务与到期调度，明确无结果、失败、暂停和完成；任务不能自动核验或结案。后续看板及完整安全/法律/许可证审查。独立 AI Context Engine 分支保持冻结。
