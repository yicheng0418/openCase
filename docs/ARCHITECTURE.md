# OpenCase 技术架构 v0.1

状态：规划，尚未实现。

## 本地架构
Rust core + SQLite；拟使用 Tauri + React/TypeScript 做桌面看板。搜索/RSS/网页变化监控经适配器调用。AI 可插拔，支持本地模型和用户明确启用的云端模型。默认无遥测、无中心数据库、无注册。网络调用可见、可暂停、有限速和预算。第三方模型不得默认收到原始敏感材料。

## 模块
- adapter-sdk：来源、权限、速率、时间窗口、可用性、错误及覆盖记录。
- discovery-engine：用户配置范围内的事件候选发现、历史回溯及语义去重。
- case-core：事件身份、可核验事项及版本管理。
- evidence-engine：出处、时间、来源独立性、矛盾、引用关系。
- detective-engine：问题提取、假设检验、反向证据与当事方回应。
- legal-guard：采集、存储、模型传输、展示与导出规则。
- lifecycle-engine：事项完成条件、状态更新、结案及重新开启。
- scheduler：本地复核、失败重试、频率和成本限制。
- dashboard：本地进度、证据、盲区和最近复核时间。

## 数据模型
Case(id, title, purpose, category, scope, created_at, last_review_at, lifecycle, attention_state)
Issue(id, case_id, question, kind, acceptance_criteria, knowledge_state, disposition_state, evidence_ids, review_due, criteria_version)
Source(id, url, publisher, published_at, accessed_at, access_state, origin_group, permission_basis)
Evidence(id, source_id, necessary_excerpt, claim, supports_or_refutes, verification_state, retention_until, access_policy)
Review(id, issue_id, query_scope, checked_sources, inaccessible_sources, result, reviewed_at, reviewer)
Correction(id, affected_ids, reason, action, timestamp) — 审计记录不得成为被删除个人信息的副本。

事实状态：unverified / corroborated / contradicted / insufficient / corrected。
处置状态：unknown / pending / partial / verified_complete / not_applicable。
工作流：candidate / open / investigating / pending / resolved / reopened / rejected。
关注状态与工作流正交：active / dormant / unknown。失效来源及搜索无结果单独保存，不得自动推出未解决或故意隐瞒。

## 进度
事实核验进度 = 满足事实核验标准的事项权重 / 适用事实事项权重。
处置进度 = 满足实际处置验收标准的事项权重 / 适用处置事项权重。
分别展示未知事项、分母、最近复核日期和实际检索覆盖；空分母显示 N/A，不显示100%。新增事项可能使进度下降，保留标准版本。无结果不算完成也不算已证实未完成。

遗忘指数研究候选：100 × 公共利益权重 × (1 - 处置完成度) × (1 - 关注度)，输入归一化；仅作本地复核优先级研究，不是违法或真实性评分。输入缺失时不评分。未校准，不进入首版默认算法。

## 数据安全
分离事件元数据、必要证据、个人信息隔离层、审计记录；依法设定期限。删除须覆盖索引、缓存、导出临时文件及可控备份，并避免日志保留内容。秘密存放在系统密钥库，不入 Git。网页及模型输出视为不可信输入，禁止自动执行其指令；外部 URL 防 SSRF，限制网络、文件和进程权限。

## Phase 4A 双核心架构（2026-12-21）
Rust 独占正式状态更新、数据库事务、来源准入及验收；Python 专注本地证据分析、图算法与后续语义/反证实验。首版通过版本化 JSON stdin/stdout 单向传输，不共享数据库写权限，不自动运行外部模型。Python 输出为建议而非 Rust 命令。先用标准库实现可复现的图组件算法，按需求再引入科研库；不预设 PyO3。Python 进程并非沙箱，部署时仍需操作系统权限隔离。见 [Phase 4A](PHASE-4A.md)。
