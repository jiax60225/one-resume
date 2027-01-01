# one-resume 项目规范

Rust + Win32 的 Windows 托盘工具，按 One 主项目展示 Codex 终端。后续 CLI 在数据源层扩展。

## 入口

- src/ 存放窗口、项目模型和 One 只读查询。docs/ 记录数据边界。
- [使用说明](README.md) · [进度与验证](ROADMAP.md) · [数据说明](docs/one.md)

## 工程约束

- 使用 cargo fmt、cargo test、cargo build --release。Windows 运行需要 winsqlite3.dll。
- One 数据库只读打开。项目以完整路径区分，不能用项目显示名关联配置。
- 不记录提示词和凭据。仅检查 Codex 事件、额度信息和本工具固定消息的回执。自动投递需明确开启对应项目，手动投递需确认具体会话和轮次。测试投递仅用模拟终端。列表折叠和项目开关相互独立。
