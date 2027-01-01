# Simplified Chinese word list

The words TMOP uses in Simplified Chinese, so that the same thing has the same name on every page. It is for everybody who
writes or reads the texts in [`src/i18n/zh-CN.txt`](../../src/i18n/zh-CN.txt); that file says at its top how it is written.

**Nobody who speaks Chinese has read all the texts yet**, so the language is marked as experimental in *Settings*. The names of
the pages come from a contributor ([#275](https://github.com/tekikaito/tmop/pull/275)). Corrections are welcome, also of single
words.

Rules for the texts:

- The reader is not addressed: no 你 and no 您. A button is a verb (删除, 取消), a question names what happens (删除文件？), a hint is
  impersonal.
- Words follow Simplified Chinese Windows and its Task Manager where they have one (结束任务, 提交大小, 句柄).
- 内存 is memory, 磁盘 a disk, 磁盘空间 the room on it. 存储 is not used for memory.
- Sentences have the full-width signs ，。：；？！（）and the quotes “ ”. Figures, paths, commands and names keep the signs they have.
- A space stands between Chinese characters and a Latin word or a figure (3 个进程, 打开 TMOP), none beside a full-width sign and
  none before %.
- A count has its measure word: 个进程, 个文件, 项, 次, 个容器.
- "…" stays one sign, without a space before it (正在读取…).
- Units, PID, CPU, GPU and VRAM stay (显存 is used in sentences). "/s" stays. A length of time in a sentence is 秒, 分钟, 小时, 天; "s", "min" and "h"
  stand only in tables, tiles and beside graphs.
- Figures keep the decimal point.
- Technical error messages of the system stay English, with a translated sentence in front: 删除失败：Access is denied.
- The command line, `--dump`, `--json`, the MCP server, the keys of files and what a model is told are never translated.
- "stays" marks a word that is not translated on purpose.

## Pages and navigation

| English | Chinese | Note |
|---|---|---|
| Summary | 系统概览 | sidebar: 概览 |
| Performance | 性能 |  |
| Processes | 进程 |  |
| Docker | Docker | stays |
| System Info | 系统信息 | sidebar: 系统 |
| App history | 应用历史记录 | sidebar: 历史 |
| Startup apps | 启动应用 | sidebar: 启动项 |
| Users | 用户 |  |
| Services | 服务 |  |
| Power & Freq | 功耗与频率 | sidebar: 功耗 |
| Flight Recorder | 飞行记录仪 | sidebar: 记录仪 |
| Connections | 网络连接 | sidebar: 连接 |
| Installed Apps | 已安装的应用 | sidebar: 应用 |
| Drivers | 驱动程序 | sidebar: 驱动 |
| Kernel modules / Kernel extensions | 内核模块 / 内核扩展 | Linux / macOS |
| Disk Space | 磁盘空间 | sidebar: 磁盘 |
| Benchmarks | 基准测试 | sidebar: 基准 |
| Findings | 发现的问题 | sidebar: 问题 |
| Settings | 设置 |  |
| Popout | 浮窗 |  |

## Header, status bar and window

| English | Chinese | Note |
|---|---|---|
| Open TMOP / Exit | 打开 TMOP / 退出 | menu of the icon |
| Refresh now | 立即刷新 |  |
| Native providers healthy | 数据源正常 |  |
| Generation | 采样 | the number of the sample |
| Up / Up time | 正常运行时间 |  |
| held | 上次读数 | a reading that is kept from before |
| {} ago | {}前 | 12 秒前 |
| No reading | 无读数 |  |
| No new readings | 无新读数 |  |
| N/A | 不可用 |  |
| Compact mode / Full view | 精简模式 / 完整视图 |  |
| Skin | 皮肤 |  |
| Minimize / Maximize / Restore / Close | 最小化 / 最大化 / 还原 / 关闭 |  |
| Ctrl / Shift / Del / Enter / Alt / Esc | the same | names of keys |

## Settings

| English | Chinese | Note |
|---|---|---|
| Appearance | 外观 |  |
| Graphs | 图表 | one graph: 图表 |
| General | 常规 |  |
| Alerts | 警报 |  |
| Window management | 窗口管理 |  |
| Other options | 其他选项 |  |
| Skins and files | 皮肤和文件 |  |
| About | 关于 |  |
| History | 历史记录 |  |
| Assistant | 助手 |  |
| Notification area | 通知区域 |  |
| Task Manager | 任务管理器 |  |
| Theme | 主题 |  |
| System / Dark / Light | 跟随系统 / 深色 / 浅色 |  |
| Palette | 配色方案 | their own names stay English: Classic Dark, Starry Night |
| With drawings / decorations | 带图案 / 装饰 |  |
| Low-power mode | 低功耗模式 | TMOP's own |
| Update speed | 更新速度 |  |
| Paused | 已暂停 |  |
| Default start page | 默认起始页 |  |
| Always on top | 置于顶层 |  |
| Start with Windows | 随 Windows 启动 |  |
| shortcut | 快捷键 |  |
| notification | 通知 |  |
| limit | 阈值 | of an alert |
| on battery / on mains power | 使用电池 / 接通电源 |  |
| Highlight | 突出显示 |  |
| Release notes | 发行说明 |  |
| Skip this version / Later | 跳过此版本 / 稍后 |  |
| administrator permission | 管理员权限 |  |
| security software | 安全软件 |  |
| Dismiss | 忽略 | a banner |
| Reset | 重置 |  |
| built-in | 内置 |  |

## Table columns and measured values

| English | Chinese | Note |
|---|---|---|
| Name / Status / Type | 名称 / 状态 / 类型 |  |
| State | 状态 |  |
| Memory / Disk / Network | 内存 / 磁盘 / 网络 |  |
| Read / Write | 读取 / 写入 |  |
| Receive / Send | 接收 / 发送 |  |
| Page faults / Hard faults / Page-ins | 页面错误 / 硬页面错误 / 页面调入 |  |
| Command line | 命令行 |  |
| Threads / Handles | 线程 / 句柄 |  |
| Session | 会话 |  |
| Priority | 优先级 |  |
| Parent / Parent PID | 父进程 / 父 PID |  |
| Commit size / Committed | 提交大小 / 已提交 |  |
| Working set | 工作集 |  |
| Image path | 映像路径 |  |
| Power | 功耗 | of a part or a process |
| Publisher | 发布者 |  |
| Size / Modified / Location | 大小 / 修改时间 / 位置 |  |
| Protocol | 协议 |  |
| Local address / Remote address | 本地地址 / 远程地址 |  |
| endpoint | 端点 |  |
| Throughput / Bandwidth / Latency | 吞吐量 / 带宽 / 延迟 |  |
| Scope | 范围 |  |
| Active time | 活动时间 |  |
| Utilization / usage | 利用率 / 使用率 | 利用率 for CPU, GPU and disk; 使用率 elsewhere |
| Clock speed / Base speed / Boost | 频率 / 基准速度 / 睿频 | a clock in MHz or GHz is 频率 |
| Cores / Logical processors / socket | 内核 / 逻辑处理器 / 插槽 |  |
| In use / Available / Cached | 使用中 / 可用 / 已缓存 |  |
| Dedicated / Shared GPU memory | 专用 / 共享 GPU 内存 |  |
| Page file / Swap | 页面文件 / 交换空间 |  |
| Virtual machine / Virtualization | 虚拟机 / 虚拟化 |  |
| Unified memory | 统一内存 |  |
| Engine (of a GPU) | 引擎 | a Docker engine is Docker 引擎 or 引擎, too |
| Temperature / Thermals | 温度 |  |
| Hot spot / Memory junction | 热点 / 显存结温 |  |
| Power plan / Power profile / Energy mode | 电源计划 / 电源配置文件 / 能源模式 | Windows / Linux / macOS |
| sample / reading | 采样 / 读数 |  |
| peak / average / idle | 峰值 / 平均 / 空闲 |  |
| now (end of a graph) | 现在 |  |
| last {} (time shown) | 最近 {} |  |

## Buttons and actions

| English | Chinese | Note |
|---|---|---|
| End task / End task tree | 结束任务 / 结束进程树 |  |
| Force quit | 强制退出 |  |
| Suspend / Resume | 挂起 / 恢复 | a process |
| Run new task | 运行新任务 |  |
| Run as administrator | 以管理员身份运行 |  |
| Open file location | 打开文件所在的位置 |  |
| Properties | 属性 |  |
| Search online | 在线搜索 |  |
| Create dump file / memory dump | 创建转储文件 / 内存转储 |  |
| Set priority / Set affinity | 设置优先级 / 设置相关性 |  |
| View details | 查看详细信息 |  |
| Find what's using a file | 查找占用文件的程序 |  |
| Group by app / Tree view | 按应用分组 / 树状视图 |  |
| Refresh / Cancel / Copy | 刷新 / 取消 / 复制 |  |
| Delete / Remove | 删除 / 移除 |  |
| Delete permanently | 永久删除 | never softer, never only 删除 |
| Move to {} | 移到{} | {} = 回收站 (Windows), 废纸篓 (macOS and Linux) |
| cannot be undone | 无法撤消 |  |
| Start / Stop / Restart | 启动 / 停止 / 重新启动 | a service or a container |
| Enable / Disable | 启用 / 禁用 |  |
| turn on / turn off | 开启 / 关闭 | a setting |
| Test / Scan / Stop scan | 测试 / 扫描 / 停止扫描 |  |
| Clean up | 清理 |  |
| Browse… | 浏览… |  |
| Don't ask again | 不再询问 |  |
| Send signal | 发送信号 | the names of the signals stay |
| Continue / Retry | 继续 / 重试 |  |
| Save / Export / Import | 保存 / 导出 / 导入 |  |
| could not … / … failed | 无法… / …失败 |  |

## States and ratings

| English | Chinese | Note |
|---|---|---|
| Running / Stopped / Paused | 正在运行 / 已停止 / 已暂停 |  |
| Starting / Stopping | 正在启动 / 正在停止 |  |
| Suspended | 已挂起 |  |
| Not responding | 无响应 |  |
| Exited | 已退出 |  |
| Boot / System / Automatic / Manual / Disabled | 引导 / 系统 / 自动 / 手动 / 已禁用 | start types |
| Enabled / Failed | 已启用 / 失败 |  |
| Apps / Background processes | 应用 / 后台进程 |  |
| Access denied | 拒绝访问 |  |
| Low / Below normal / Normal / Above normal / High / Realtime | 低 / 低于正常 / 正常 / 高于正常 / 高 / 实时 |  |
| Efficiency mode | 效率模式 |  |
| Established / Listening | 已建立 / 正在侦听 | other states of TCP keep the names of the protocol |
| Read-only | 只读 |  |
| Asleep | 休眠中 |  |
| Info / Warning / Error / Critical | 信息 / 警告 / 错误 / 严重 |  |
| Elevated | 偏高 |  |
| Everything looks good. | 一切正常。 |  |
| Safe to remove / Check first / Your decision | 可安全移除 / 先检查 / 自行决定 | the three levels of a candidate |

## Assistant

| English | Chinese | Note |
|---|---|---|
| model | 模型 |  |
| Explain / Diagnose | 解释 / 诊断 |  |
| What is sent? / What may be sent | 会发送什么？ / 允许发送的内容 |  |
| Numbers / Names / Paths | 数字 / 名称 / 路径 | the three privacy levels; the same everywhere |
| Key / key store | 密钥 / 密钥存储 | keychain: 钥匙串 |
| your network / the internet | 本地网络 / 互联网 |  |
| service (of the assistant) | 服务商 | a Windows service is 服务 |
| token limit | token 上限 |  |
| schema / tool | 架构 / 工具 |  |
| Answer from a model. It can be wrong. | 模型给出的回答，可能有误。 |  |

## Findings and disk space

| English | Chinese | Note |
|---|---|---|
| finding | 问题 | 3 个问题 |
| Recorded problems | 已记录的问题 |  |
| source | 来源 |  |
| read in part / not read | 部分读取 / 未读取 |  |
| Severity | 严重性 |  |
| candidate | 候选项 | Clean-up candidates: 清理候选项 |
| leftovers | 残留 |  |
| installers and archives | 安装程序和压缩包 |  |
| duplicate files | 重复文件 | kept copy: 保留的副本 |
| Folder / drive / volume | 文件夹 / 驱动器 / 卷 |  |
| item | 项目 | something to delete; 3 个项目 |
| Recycle Bin / Trash | 回收站 / 废纸篓 |  |
| Windows Disk Cleanup | Windows 磁盘清理 |  |
| freed | 已释放 |  |
| skipped | 已跳过 |  |
| system folder / home folder | 系统文件夹 / 主文件夹 |  |
| mount point / drive root | 挂载点 / 驱动器根目录 |  |
| credentials / password | 凭据 / 密码 |  |
| game saves | 游戏存档 |  |
| Battery / battery health / charge cycles | 电池 / 电池健康 / 充电循环 |  |
| Charging / Discharging / Fully charged | 正在充电 / 正在放电 / 已充满 |  |
| Low Power Mode (macOS) | 低电量模式 |  |
| Balanced / Power saver / Performance | 平衡 / 节能 / 性能 | Linux profiles |
| Recording / to record / playback | 录制文件 / 录制 / 回放 |  |
| flight ring | 循环缓冲区 | the last minutes the recorder keeps |
| event / event log | 事件 / 事件日志 |  |
| crash / blue screen | 崩溃 / 蓝屏 |  |
| device / driver | 设备 / 驱动程序 |  |
| Registry | 注册表 |  |
| Sign-in | 登录 |  |
| unit (systemd) | 单元 |  |
| this PC | 此电脑 | 计算机 where Windows says so (计算机名) |
| account | 帐户 |  |
| click | 单击 |  |
| (est.) | 估计 |  |
| sparkline | 迷你图 |  |
| CPU package | CPU 封装 |  |
| masked (systemd) | 已屏蔽 |  |
| Vendor / Manufacturer | 供应商 / 制造商 |  |
| Service Control Manager | 服务控制管理器 |  |
| Third party | 第三方 |  |
| Secure Boot | 安全启动 |  |
| Sequential / random | 顺序 / 随机 | benchmarks |

## Docker

| English | Chinese | Note |
|---|---|---|
| container / image / volume / network | 容器 / 镜像 / 卷 / 网络 |  |
| stack | 堆栈 |  |
| host / engine | 主机 / 引擎 |  |
| Prune | 清理 | in menus and headings with what it is about: 清理未使用的镜像 |
| dangling (image) | 悬空 |  |
| Pull | 拉取 |  |
| Compose, Compose file | Compose, Compose 文件 | stays |
| Down (a stack) | 停止并移除 |  |
| Kill (a container) | 强制停止 |  |
| Pause / Resume | 暂停 / 恢复 | a container |
| Inspect / Stats / Logs / Exec | 检查 / 统计 / 日志 / Exec |  |
| port / label / tag / digest | 端口 / 标签 / tag / 摘要 |  |
| restart policy | 重启策略 |  |
| unused | 未使用 |  |
| build cache | 构建缓存 |  |
