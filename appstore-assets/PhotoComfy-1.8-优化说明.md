# PhotoComfy 1.8 优化说明

## 版本信息

- 应用名称：PhotoComfy
- 当前版本：1.8（`CFBundleShortVersionString`；仓库根 `Cargo.toml` 按 Cargo 要求写作 `1.8.0`）
- App Store Connect 构建号：13（已上传，2026-12-14 收到 `Upload succeeded`，Apple 正在处理）
- 发布方式：只上传 App Store Connect 供 TestFlight 内测；不创建 Git tag 和 GitHub Release，不提交审核
- Bundle ID：`photoComfy`
- 支持设备：iPhone、iPad
- 对照版本：1.7

## 新增：导入自己的字体

- Type 工具的字体菜单新增文件夹按钮，可从“文件”、iCloud Drive 和其他文档服务导入
  `.ttf`、`.otf`、`.ttc`、`.otc` 字体文件。
- 导入后，文件中的全部字体家族会出现在字体列表中，并自动选中第一个家族；当前选中的文字、
  文字插入点或下一次新建的文字图层可以直接使用。
- 已使用导入字体的文字会重新渲染；选项栏、字符样式和字形面板的字体菜单均提供同一入口。
- 有效字体副本保存在应用数据目录的 `Fonts/`，重新启动后自动恢复；同一内容重复导入只保留一份。
- 无法读取的字体或超过 256 MB 的文件会被拒绝，并显示原因，不会保存损坏副本。
- Web 端没有持久化字体目录，因此不显示导入入口。

## 已完成的验证

- `cargo fmt --all -- --check` 通过；`photocraft-ui-egui` 库目标 Clippy（`-D warnings`）通过。
- 新增定向测试通过：无效扩展名和损坏数据不写入、有效字体导入、重复内容去重、新 App 实例从
  `Fonts/` 目录恢复。
- 字体菜单与预览定向测试 77 项通过；生成入口定向测试 5 项通过；iOS 外壳测试 25 项通过。
- 桌面端 `cargo build -p photocraft` 成功。
- iOS 27.0 模拟器（iPad Pro 11 英寸 M5）无 AIGC Release 构建成功，日志确认
  `AIGC transport: disabled (explicit override)`。
- 使用真实系统“文件”选择器完成两次导入：`ImportMono.ttf` 后选中 `JetBrains Mono`；未内置的
  `ProbeArial.ttf` 后选中 `Arial`，状态栏显示导入结果，应用 `Fonts/` 目录出现对应文件。
- 终止并重启 App 后，字体菜单搜索 `Arial` 只显示恢复的字体；文件、窗口菜单和已有中文分组、
  样张保持正常。

- 设备架构无 AIGC Release Clean Archive 成功；archive 中确认 `photoComfy`、`1.8 (13)`、
  Team `V9F6BSTSND`，日志为 `AIGC transport: disabled (explicit override)`，字体许可证已打包。
- 2026-12-14 使用 Xcode `exportArchive`（现有 `ExportOptions.plist`，`destination=upload`）
  上传成功，ASC 返回 `Upload succeeded` / `Uploaded package is processing`，命令以
  `EXPORT SUCCEEDED` 结束。另有 dSYM 符号上传警告：archive 未包含对应 UUID 的 dSYM；IPA 已上传。

未完成：Android SDK 不在本机默认或常见安装路径，未执行 Android 构建及设备验证；未在真机上
验证。上传成功仅代表 App Store Connect 已接收构建，不代表通过 App Review；未提交审核、未创建
Git tag 或 GitHub Release。
