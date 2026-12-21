# 研发路线与开源生态 v0.1

| 阶段 | 交付与验收 |
|---|---|
| 0 | 宪章、数据模型、RDVP、威胁模型；法律待审查事项清单 |
| 1 | Rust/SQLite 本地事件与事项状态机；合成数据单元测试 |
| 2 | 用户配置的搜索/RSS/网页适配器；权限、限速、覆盖及失败日志 |
| 3 | 可插拔AI候选事项提取；证据约束、人工确认 |
| 4 | 来源归并、证据图、反证与纠错；RDVP和隐私测试 |
| 5 | 有限历史回溯、候选事件发现；通过专项评估后扩大范围 |
| 6 | 定期复核、增量更新、结案及重新开启 |
| 7 | 本地桌面看板：事实与处置双进度、未知和盲区 |
| 8 | 社区适配器规范、许可证及供应链审查、发布评估 |

## 复用候选（待逐项审计及部署验证）
- [SearXNG](https://github.com/searxng/searxng)：聚合搜索。
- [RSSHub](https://github.com/DIYgod/RSSHub)：RSS适配。
- [TrendRadar](https://github.com/sansan0/TrendRadar)：热点监控。
- [ArchiveBox](https://github.com/ArchiveBox/ArchiveBox)：网页归档（须遵守权限与留存规则）。
- [changedetection.io](https://github.com/dgtlmoon/changedetection.io)：网页变化检测。
- [FollowTheMoney](https://github.com/opensanctions/followthemoney)：实体数据模型参考。
- [NewsFlow](https://github.com/Yaogui415/newsflow-oss)、[OSINT Copilot](https://github.com/OSINT-Copilot/osint-copilot)、[NewsTrace](https://github.com/teenatom17/NewsTrace)：事件工作流、调查工作区与演化算法调研候选。

不直接复制未经审计的代码；优先独立工具接口。API/进程隔离不当然消除许可证义务，须审查具体版本、组合与分发方式。核心拟 Apache-2.0，尚待确认并添加正式 LICENSE。

## 自研重点
事件身份、未决事项识别、核验/处置双进度、有限回溯、复核调度、结案重开及 legal-guard。热度与解决度独立；没有公开结果的事件保持未知，不以负面事件数量评价系统。

## 当前状态
截至 2026-12-17，Phase 2B 已通过 CI，累计 49 项测试。已完成本地状态机、SQLite、合成材料准入、离线适配器、案件增量读取。未接入真实互联网来源、真实事件或外部模型，尚未完成法律及许可证审查。

## 主线优先级调整（2026-12-17）

- Phase 2C：完成事件追踪所需的数据源准入、安全适配器、覆盖记录及本地工具接口；真实数据启用须先完成专项评估。仅做本项目需要的 AI 接口。
- Phase 3—8：继续原定的未决事项识别、证据核验、历史回溯、持续复核、本地看板及发行审查。
- 通用 AI 持久化记忆、跨领域状态管理、通用 MCP 基础设施和系统性 Token 成本基准研究暂不列入主线交付，不作为其完成前置条件。另立分支 `research/ai-context-engine`，[研究备忘录](research/AI-CONTEXT-ENGINE.md)，主项目完成后再启动。已有上下文接口保留，不回滚经过测试的代码。

主项目完成标准：事件从合法信息源接入、候选识别、人工确认、证据核验、复核、结案/重开直至本地看板形成闭环；完成安全、数据治理、许可证及适用法律审查。未达到上线条件的功能保持禁用，不以扩大采集范围作为完成标准。

Phase 2C：固定 HTTPS 网关原型已提交，默认不编译网络传输；无真实来源批准。下一步为安全评估、RSS/公告结构解析及候选事项工作流（先合成样本），不得将预览内容直接写入正式证据库。

Phase 2D：合成 RSS/Atom/JSON 公告解析与确定性候选事项规则已提交；Phase 3 优先完善候选工作区、来源锚点、去重及人工复核，再接入可插拔语义提取。真实网络及材料持久化仍需独立批准。

Phase 3A：材料指纹、声明式事件关联、人工确认的事项去重和来源锚点事务原型已提交。Phase 3B：受约束的语义候选接口及合成对照样本；不允许模型直接归并、核验或结案。

Phase 3B：受约束的本地语义提供器接口及引用验证原型已提交，尚未接入实际模型。Phase 4A：证据图、来源独立性、明确的支持/反驳关联、撤回及矛盾复核，先完成合成闭环。

Phase 4A：Rust + Python 双核心，事项级证据图与保守分组；Phase 4B 在此基础上实现反证复核及核实任务规划。暂不拓展通用 AI 研究分支。
