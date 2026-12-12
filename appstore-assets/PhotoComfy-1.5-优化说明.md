# PhotoComfy 1.5 优化说明

## 版本信息

- 应用名称：PhotoComfy
- 当前版本：1.5（`CFBundleShortVersionString`；仓库根 `Cargo.toml` 按 Cargo 要求写作 `1.5.0`）
- App Store Connect 构建号：12
- 发布方式：只上传 App Store Connect 供 TestFlight 内测；本版本未创建 Git tag 和 GitHub Release，未提交审核
- Bundle ID：`photoComfy`
- 支持设备：iPhone、iPad
- 对照版本：1.4

## 1. 笔刷导入支持 Procreate 格式（.brushset / .brush）

- 画笔库现在可以导入三种文件，入口不变（“窗口 › 画笔设置 › 画笔”标签右下角的文件夹按钮，
  提示文字改为“导入画笔… (.abr, .brushset, .brush 或图像)”）：
  - `.abr`：Photoshop 笔刷库（之前已支持）。
  - `.brushset`：Procreate 的笔刷套装，按套装自己的顺序导入每一支笔刷。
  - `.brush`：Procreate 的单个笔刷。
- 每个文件成为一个以文件名命名的画笔组，第一个笔刷成为当前画笔；状态栏显示
  “已从 <文件名> 导入 N 个画笔”。同名组已存在时先询问：导入为新组、替换或取消。
- File › Open、拖入文件、画笔选择器里的“导入画笔…”以及预置管理器的“载入…”都认这三种文件。
- Procreate 笔刷的转换（`crates/io/src/brushset.rs`）：文件里的形状图成为采样笔尖，纹理图成为纹理；
  大小、间距、压力大小 / 圆度 / 不透明度 / 流量、散布与数量、角度跟随笔画或笔尖倾斜、翻转抖动、
  颜色抖动、平滑、湿边、混合模式，以及组合笔刷的第二个笔刷（转为双重画笔）都按公开整理的格式
  说明映射到 PhotoComfy 的画笔模型。
- 不在文件里的东西如实说明：很多 Procreate 笔刷只引用 Procreate 自带的形状图或纹理图，这些图像不在
  `.brush` 文件里，也不能随应用分发。导入时用相近的圆头（Hard / Point / Oval 硬边、Soft 软边）或
  程序纹理代替。压力锥度、速度动态、湿混、随压力变色等没有对应功能的设置保持默认。
- 引擎命令 `brush.presets.importBrushset`，参数与 `brush.presets.importAbr` 相同
  （`path` / `data`、`group`、`replace`、`select`），结果多出 `warnings`（按文件汇总的说明）。
- 细节与映射表见 `docs/photocomfy-brushes.md`。

### 需要知道的近似

- Procreate 的大小是相对画布的归一化值，文件里没有像素数。导入按“满大小 = 500 px”换算，并限制在
  250 px 以内；笔刷保存的滑杆位置靠近上限时（纹理类、勾线类常见），导入后的大小会偏大，把大小滑块
  调小即可。
- 纹理类笔刷里间距为 0 的（勾线、厚涂常见）按 1 % 间距落印，图章很密。

## 2. 同名组导入询问补全中文

“导入画笔 / 导入渐变”询问里的说明文字和“导入为新组”按钮之前只有英文，现在简体、繁体中文界面下
都是中文（“导入为新组”“替换”“取消”）。

## 已完成的验证

- `photocraft-io`：Procreate 文件的读取（ZIP、二进制 / XML 属性列表、`NSKeyedArchiver`、UTF-16、
  宽引用、损坏与截断输入）、映射、替代品说明共 13 项测试通过；另对 8 个真实 Procreate `.brush`
  文件做了读取冒烟（本地样本，不入库）。
- `photocraft-engine`：`brush.presets.importBrushset` 加入画笔库、从文件读取时以文件名为组名、
  `replace`、错误输入不改动画笔库，并用导入的笔刷真实落笔检查像素（采样笔尖留下间隔的图章，
  圆头留下连续线）；`preset_import_cmds` 18 项通过。
- `photocraft-ui-egui`：File › Open、导入按钮、拖放按扩展名分流到新命令，同名组询问，导入完成的
  状态栏提示；`preset_files_ui`、`file_open`、`jobs_ui`、`brushes_tab`、`i18n::tests` 等受影响测试通过。
- `cargo fmt --all -- --check` 干净；`photocraft-io`、`photocraft-engine`、`photocraft-automation`、
  `photocraft-ui-egui` 的库目标 `clippy -D warnings` 干净。
- iOS 27.0 模拟器（iPad Pro 11 英寸，无 AIGC Release 构建，XCUITest 真实点击，
  脚本 `apps/photocraft-ios/uitest/brush-import.json`）：
  - 从“窗口 › 画笔设置 › 画笔”点导入按钮，系统文件选择器里 `.BRUSHSET`、`.BRUSH`、`.ABR` 都可选。
  - 导入 `Ink Test Set.brushset`（5 支，由真实 Procreate 笔刷组成）：状态栏“已从 Ink Test Set 导入 5 个画笔”，
    预设数 36 → 41，新组以文件名出现。
  - 在搜索框输入“Grass Big”找到导入的笔刷并点选：画笔设置显示大小 207.3 px、间距 49 %、形状动态开启，
    笔画预览用文件里的草叶形状沿笔画落印（笔尖随笔画方向旋转）。
  - 导入单个 `ap_grass_big.brush`：1 支，组名 `ap_grass_big`，重名笔刷自动成为“Grass Big 2”。
  - 导入 `photocraft-test-brushes-01.abr`：6 支。
  - 再次导入同名套装：出现“导入画笔”询问；“取消”后预设数不变（48），“导入为新组”后出现
    “Ink Test Set (2)”，预设数 48 → 53。
- 模拟器验证中发现并修复：把 `NSKeyedArchiver` 的空值（字面量 `"$null"`）当成了名为“$null”的
  自带图像，导致没有纹理的笔刷被错误地加上程序纹理；修复后“Grass Big”不再显示纹理。

未验证：真机上用 Apple Pencil 落笔（iPad 上只有 Pencil 能绘画，XCUITest 的触摸是手指，按设计不落笔；
落笔由引擎测试的像素检查覆盖）；iPhone 上未逐项点开（代码与 iPad 共用）；Android 构建（共享代码同样
编入 Android，未运行）。另有既有的 `i18n::live_tests` 8 项在本机一直失败（epaint 缺字形，在改动前的
HEAD 上同样失败），与本次改动无关。

## 面向用户的简短更新说明

画笔库新增 Procreate 笔刷导入：在“画笔设置 › 画笔”里点导入按钮，选择 `.brushset` 套装或单个 `.brush`
文件即可，`.abr` 和图片仍可从同一入口导入。
