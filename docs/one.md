# One 数据边界

## 会话显示

本机 One 0.2.2 的 task_sessions.session_status 定义 9 种状态。starting 表示启动中，thinking 和 tool_running 归入运行中，waiting_approval 和 waiting_input 分别显示等待审批和等待输入。idle 默认折叠，closed 排除，error 和 unknown 显示异常和状态未知。终端的 running 仅说明绑定存在，不能据此认定任务正在执行。等待审批或输入本身不会触发额度续跑。

## 项目关联

读取 ONE_DATA_DIR 指向的目录，默认使用 %APPDATA%\One。通过系统 winsqlite3.dll 以 SQLITE_OPEN_READONLY 打开 one.db。

task_projects 的主项目通过 task_id 关联 task_sessions，仅接受 native_agent_type 为 codex 的记录。项目可有历史会话，终端计数仅包括任务与会话同时匹配、绑定 running、会话与绑定均未关闭的记录。按项目路径和会话标识去重。

“已连接”表示能读取数据库，不证明 One 进程在线。仅对已选项目增量解析 Codex 会话日志，核对 CLI 来源、原生 UUID、项目目录、当前轮次及额度窗口。用户事件用于取消过时的任务和识别固定续跑指令，不保存对话正文。其他 CLI 未启用。

窗口状态仅影响本工具。投递前检查旧版 Python 守护的会话锁和已发送轮次。本工具按会话和轮次在投递前写入尝试记录，兼容旧版的 5 个记录位置。两个程序的尝试记录独立，请勿并行守护同一会话。

续跑日志中的任务项目 ID 来自 task_projects.task_project_id，只用于追溯本次调用。项目设置仍使用完整路径关联。启动及跨天时只清理日志目录中超过 7 个自然日保留窗口的 `resume-YYYY-MM-DD.log`，不会清理 attempts 防重记录。
