# Phase 2B — AI 原生上下文协议

日期：2026-12-17。Phase 2A CI 40 项测试成功。本轮新增 9 项测试，累计 49 项测试已通过 CI。

## 接口
- Digest: 当前版本、代际、事实及处置双进度计数、未决事项总数。没有正文、备注或模型生成摘要。
- Changes: 传入上次游标；同代际同 revision 返回 Unchanged；变化时返回最新 digest 和分页的最小操作元数据；代际不同、非法版本或历史缺口返回 ResetRequired。
- OpenIssues: 按当前游标分页读取未决事项、标准与状态；文本超长按 UTF-8 字符边界截取并标记。
- EvidenceRefs: 按事项分页读取有效留存期内的候选证据引用、状态、声明来源组与验收关联；撤回证据不返回。
- 所有请求走同一 SQLite 读事务，重新执行留存检查。分页要求精确游标；变化后重新获取。最多 50 条/页，序列化 JSON 上限 64 KiB；超限报错不假装完整。此上限是字节而非 token。

## 版本迁移
SQLite schema 1 -> 2；新增 case_identity 及随机 128 位代际标识。旧案迁移时生成；删除时级联删除；重建同名案件不会复用上下文游标。原有写入 API 仍只比较 revision，尚未修复其删除重建 ABA 问题；后续写入端必须绑定代际。快照仍为 v2。

## 使用
```sh
cargo test
cargo run --bin opencase-local -- workspace.sqlite init-demo
cargo run --bin opencase-local -- workspace.sqlite digest DEMO-001
```
其余查询通过 Rust context::query 调用。仅本地、合成测试，不是 MCP server。Changes 仅提供操作元数据和最新状态，不提供逐字段历史差异；不保留删除材料来制造 diff。客户端收到变化时按需刷新分页，收到 reset 或保留期限错误须停止使用旧缓存；已传输数据不能远程撤回。尚无逐项详情接口供读取截断原文；无真实证据正文、外部 AI、自动提交核验或网络采集。自由文本仍需隐私审查，不能当作可执行指令；不得直接向云端发送。

## Token 评估
后续对相同合成任务测量全量输入、检索增强输入和增量协议实际 tokenizer 长度、调用成本、准确性及反证覆盖；缓存成本单列。当前只有结构化及字节预算，未测真实 token 节省比例。

## 下一步
Phase 2C 优先回到 OpenCase 事件追踪主线：信息源准入、安全适配器及事件任务所需的本地接口。通用 AI 上下文基础设施与系统性 Token 成本实验另立研究分支，主项目完成后再启动。见 [研究备忘录](research/AI-CONTEXT-ENGINE.md)。真实来源仍需专项审查、接入安全及权限治理。正式许可证、数据库加密等既有问题未解决。
