# Phase 2A — 离线适配器与 AI 外接能力

日期：2026-12-17。Phase 1C CI 成功（31 项测试）。本轮新增 9 项测试，实际结果见 GitHub Actions。

## 定位
OpenCase 是供人和 AI 使用的外部确定性状态管理引擎。模型不必每轮重读全部材料；程序负责检索范围、预算、候选归并、状态和规则检查。模型负责语义理解与证据判断。未来接入 MCP/CLI/API，使用紧凑上下文与按需证据读取；当前尚未提供 MCP server 或 LLM 接入。

## 离线协议
SourceMode 表示 SearchIndex/Feed/NoticeIndex/ChangeMonitor 四种未来接入形态；当前均由内存合成 Fixture 模拟，尚无真实适配器实现。显式选择来源、标签、闭区间时间范围和每源结果限制。检索只返回候选引用、声明来源组、时间和覆盖记录，不返回网页全文。来源组由测试数据指定，并非自动证实独立性。

状态分别记录 Found、EmptyWithinScope、Truncated、AccessDenied、AccessUnknown、Unavailable、RateLimited、Cooldown、BudgetExhausted。只有所有指定来源均成功且为空才允许报告“本次离线范围内未找到”；不允许推断事件已解决、未解决或存在隐瞒。失败和截断不算完整覆盖。

会话最多 32 来源、每源 1000 合成记录、每源返回最多 100 条、每会话最多 1000 次请求。失败尝试扣预算，权限拒绝和冷却跳过不扣预算。冷却基于单进程单调时钟；不是跨进程持久限流。无网络、不启动第三方进程、不处理凭证。结果包可序列化为 JSON；候选提议仅生成待验收命令，存储层仍重新检查 Legal Guard，不能直接改变进度。

## Token 优化研究
后续接口建议 get_case_digest、list_open_issues、get_changes_since、get_evidence_refs、read_evidence、submit_review。优先结构化字段和 revision 游标，按需取证；禁止把摘要当作证据，保留原始引用及核验路径。阶段 2A 只实现候选结果包，尚未实现案件增量上下文、差分游标、MCP、自动摘要或真实 token 测量。

建议 benchmark：相同事件、模型、核验任务和证据覆盖，对比全文重复输入与结构化状态+按需检索；记录实际 input/output tokens、缓存命中、调用费用、延迟和结论质量。不能以节省 token 为由省略必要反证和隐私核验；当前不宣称实测节省比例。

## 后续
Phase 2B 先完成适配器安全边界、授权来源清单、网络隔离及实际合规评估。正式启用真实来源前需确认权限、版权、数据处理及法律边界。当前仍仅合成测试；字段声明不等于真实合规，数据库未加密、留存清理未自动化，正式许可证待确认。
