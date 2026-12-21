# Phase 4A — Rust + Python 双核心与证据关系图

日期：2026-12-21。Phase 3B CI 已成功（92 项 Rust 测试）。本轮新增 3 项 Rust 测试、6 项 Python 测试及 1 个跨语言管道验收；以本轮 CI 实际结果为准。

## 边界
Rust 为唯一正式状态写入核心；Python 分析器不打开 SQLite、不发起网络请求、不提交验收命令。首版仅 Python 标准库，无第三方依赖。选择可审计 JSON stdin/stdout 而非 PyO3 或常驻服务；进程接口不等于沙箱，调用者须限制进程权限。只允许合成工作区。图包绑定代际和 revision，同一读事务执行留存检查，最多128条有效边、64 KiB JSON；超限拒绝，不静默截断。仅输出内部标识、合成来源引用、声明来源组、支持/反驳、接受/待审状态、当前验收依据及状态；不输出正文、备注和撤回证据。标识格式无法鉴定真实隐私数据。

## 关系及来源计数
第一代图为事项中心二部关系（事项—证据，证据附来源引用与声明来源组）。尚非全量事件/主张/转载图；方向仍为旧 Evidence 全局字段，尚未实现每条事项边独立方向。以相同引用 OR 相同声明来源组构造连通分量，传递归并；同源转载不能因为不同声明组重复计数。Rust 核验及恢复一致性检查对所选验收依据使用同一算法，Python 独立计算验收依据组件并比较 Rust 值。Python 另对所有已接受支持材料生成组件、反证待办及短缺提示。分组只证明观察到的依赖，不证明不同组真正独立；未识别的共同源仍可能高估。不能把组件数当真实性或概率。

兼容性：新核验规则更严格。旧数据库中若存在依赖同引用不同组才能满足阈值的已验收事项，将在读取时拒绝为 InvalidSnapshot，而非继续展示失效结论。目前尚无该特定历史状态的自动修复迁移，旧合成工作区可重建；真实数据不得使用此版本。已有普通写入 API 的代际问题及来源锚点单独删除仍未解决。

## 使用（仓库根目录）
```sh
cargo test
cargo test --features network-preview
PYTHONPATH=python python -m unittest discover -s python/tests -p 'test_*.py'
cargo run --quiet --bin opencase-graph-demo | PYTHONPATH=python python -m opencase_ai
cargo run --quiet --bin opencase-local -- workspace.sqlite graph DEMO-001 F1 | PYTHONPATH=python python -m opencase_ai
```
最后一条需预先 init-demo。Python 对协议严格校验，拒绝重复 JSON 键、未知字段、非法引用、重复边及不一致的验收依据。演示为三条同源链、另一组支持及一条待核验反证，预期两个声明支持组件；不自动改变状态。

## 后续
Phase 4B：反向求证待办、证据针对具体主张的方向及时间范围、来源独立性核实、冲突解除和更正机制。补齐历史数据复核迁移、单项删除和端到端质量测试。尚未接入真实模型、网络数据或正式法律审查；许可证、加密、供应链审计仍待完成。独立 AI Context Engine 分支不推进。
