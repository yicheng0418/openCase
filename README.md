# OpenCase

**Open-source, local-first public event and unresolved issue lifecycle management.**

**开源、本地优先的公共事件与未决事项全生命周期管理工具。**

> Time is not evidence. Silence is not resolution.
>
> 不让时间替代调查，不让热度替代事实，不让沉默替代结案。

## 项目定位

OpenCase 是用户自主部署的工具，不是新闻媒体、公共事件发布平台或中心化调查数据库。它帮助用户从合法可访问的公开来源发现事件、提取可核验问题、组织证据、追踪公开进展，并通过看板展示调查与处置状态。也适用于科研争议、产品召回、审计整改、消费维权等场景。

关注度下降并不代表问题已解决；未找到公开结果也不代表问题没有解决。

## 规划能力

- 用户指定事件、URL 或关键词；后续支持在用户配置的合法来源中自动发现候选未决事项。
- 事件语义归并、来源溯源、时间线、独立证据识别及反向求证。
- 按事项设置明确核验条件，分别计算事实核验和处置进度，展示检索覆盖范围。
- 本地定期复核、历史回溯、结案与重新开启。
- 本地看板与开放适配器接口；不承诺抓取所有互联网信息。
- 合理核实协议（RDVP）、隐私保护、纠错删除与导出审核作为核心功能。

## 默认边界

无中心事件库、无默认遥测、无需注册、不自动发布、不建立个人档案或黑名单、不绕过访问控制。不在本仓库提交真实事件数据库、个人信息、访问凭据或未经授权的材料。云端模型和第三方搜索为可选接入，须明确数据传输范围。

## 设计文档

- [项目宪章](docs/CHARTER.md)
- [架构与数据模型](docs/ARCHITECTURE.md)
- [法律约束及合理核实协议](docs/LEGAL-GUARD.md)
- [威胁模型与验收测试](docs/THREAT-MODEL.md)
- [研发路线与开源生态调研](docs/ROADMAP.md)

## 状态

Phase 6B（2026-12-23）：Phase 6A 的128项 Rust、20项 Python 测试及3项跨语言集成已通过 CI。新增来源材料指纹、首次/重复/变化识别、人工更正关联、增量记录清理及本地持久化；本轮新增10项 Rust 测试，CI 待验收。真实来源未获批准、未接入真实事件，AI、桌面看板及完整法律审查尚未完成。拟采用 Tauri、React/TypeScript 和 Apache-2.0（正式许可证待确认）。法律设计不构成法律意见或合规保证。

- [Phase 1A 实现记录](docs/PHASE-1A.md)
- [Phase 1B 实现与运行说明](docs/PHASE-1B.md)
- [Phase 1C 数据准入与核验规则](docs/PHASE-1C.md)
- [Phase 2A 适配器及 AI 上下文协议](docs/PHASE-2A.md)
- [Phase 2B AI 原生上下文接口](docs/PHASE-2B.md)
- [Phase 2C 安全信息源网关](docs/PHASE-2C.md)
- [Phase 2D 内容解析与事项提取](docs/PHASE-2D.md)
- [Phase 3A 事件身份与候选工作区](docs/PHASE-3A.md)
- [Phase 3B 受约束语义识别](docs/PHASE-3B.md)
- [Phase 4A Rust + Python 证据图谱](docs/PHASE-4A.md)
- [Phase 4B 反向求证与复核](docs/PHASE-4B.md)
- [Phase 5A 历史事件回溯](docs/PHASE-5A.md)
- [Phase 5B 历史批次与候选复核](docs/PHASE-5B.md)
- [Phase 6A 持久化复核调度](docs/PHASE-6A.md)
- [Phase 6B 增量追踪引擎](docs/PHASE-6B.md)
- [CI 测试](https://github.com/yicheng0418/openCase/actions)


## 后续独立研究（暂缓）

通用 AI 外接记忆、增量上下文和 Token 成本优化另立研究分支 `research/ai-context-engine`，在 OpenCase 主项目完成后再启动。详见 [研究备忘录](docs/research/AI-CONTEXT-ENGINE.md)。主线仅保留实现公共事件追踪所必要的 AI 接口，不扩大为通用 AI 基础设施。
