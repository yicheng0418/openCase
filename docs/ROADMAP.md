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
Phase 0 文档草案，未实现软件、未运行测试、未导入真实事件。下一阶段优先实现本地数据模型和状态机，再接入网络。