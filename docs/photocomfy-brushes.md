# PhotoComfy 笔刷导入：.abr、.brushset、.brush

PhotoComfy 的画笔库可以导入三种文件，都通过同一个入口，导入后各自成为一个以文件名命名的画笔组：

| 格式 | 来自 | 内容 |
|---|---|---|
| `.abr` | Photoshop（CS6 之前的 v1/v2、之后的 v6/v12） | 带设置的经典笔尖和采样笔尖，Photoshop CC 的文件夹作为组内子文件夹保留 |
| `.brushset` | Procreate | 一个套装：`brushset.plist` 列出顺序，每个笔刷一个 `<UUID>/` 文件夹 |
| `.brush` | Procreate | 单个笔刷，布局与套装里的一个文件夹相同 |

图片文件（PNG、JPEG、TIFF、PSD……）也能从这个入口导入，成为以图片为笔尖的画笔（深色落墨，同 Photoshop 的“定义画笔预设”）。

## 在 iPad 上导入

1. 打开“窗口 › 画笔设置”，切到“画笔”标签（画笔预设列表），点面板右下角的导入按钮
   （文件夹图标，提示文字为“导入画笔… (.abr, .brushset, .brush 或图像)”）。
2. 在系统文件选择器里选中 `.brushset`、`.brush` 或 `.abr` 文件。选择器显示所有文件，所以
   Procreate 的文件可以直接从“文件”App 的“下载”、“我的 iPad”或 iCloud 云盘里选。
3. 导入的笔刷出现在以文件名命名的组里，状态栏显示“已从 <文件名> 导入 N 个画笔”，第一个笔刷
   成为当前画笔。点选列表里的导入笔刷即可使用；在 iPad 上落笔需要 Apple Pencil。
4. 同名组已经存在时会先询问：“导入为新组”保留原有组、把文件导入为“组名 (2)”；“替换”先删除原有组里
   的全部画笔再导入（无法撤销）；“取消”不导入。

画笔工具选项里的画笔选择器也有“导入画笔…”入口（同样列出这三种文件和图片）；预置管理器的
“画笔 › 载入…”和 File › Open 打开的是同一个文件对话框。想快速找到导入的笔刷，可以在列表上方的
搜索框里输入笔刷名。

## Procreate 笔刷的转换

Procreate 的笔刷和 Photoshop 的模型并不一一对应。`.brush`/`.brushset` 里每个笔刷是一份
`NSKeyedArchiver` 写出的二进制属性列表（类 `SilicaBrush`，约 220 个设置），加上它的形状图
`Shape.png` 和纹理图 `Grain.png`（白色落墨）。读取和映射在 `crates/io/src/brushset.rs`，结果与
`.abr` 的读取（`crates/io/src/abr_map.rs`）是同一种类型，所以引擎用同一条路径把它们加入画笔库
（`brush.presets.importBrushset`，与 `brush.presets.importAbr` 参数相同：`path`/`data`、`group`、
`replace`、`select`）。

| Procreate 设置 | 转换为 |
|---|---|
| `Shape.png` | 采样笔尖（缩放到最长边 1024 px）；`shapeInverted` 反转 |
| `shapeAngle`、`shapeRoundness`、`shapeRotation`、`shapeAzimuth`、`shapeRoll` | 笔尖角度、圆度，以及“角度”动态跟随笔画方向 / 笔尖倾斜 / 笔杆旋转 |
| `maxSize`、`minSize`、`paintSize` | 大小（像素，见下面的近似） |
| `plotSpacing` | 间距（按 Procreate 的幂曲线换算成直径百分比，最小 1 %） |
| `dynamicsPressureSize`、`dynamicsJitterSize`、`dynamicsTiltSize` 及其曲线 | 形状动态 › 大小（压力或倾斜，最小直径 = 1 − 压力大小） |
| `dynamicsPressureShapeRoundness`、`…Minimum`、`dynamicsTiltShapeRoundnessMinimum` | 形状动态 › 圆度 |
| `plotJitter`、`plotJitterLongitudinal`、`shapeCount`、`shapeCountJitter`、`shapeScatter` | 散布（数量、抖动、两轴）与角度抖动 |
| `shapeFlipXJitter`、`shapeFlipYJitter` | 形状动态 › 翻转 X / Y 抖动 |
| `maxOpacity`、`minOpacity`、`paintOpacity`、`dynamicsPressureOpacityTransfer`、`dynamicsTiltOpacity`、`dynamicsTiltGradation`、`dynamicsJitterOpacity` | 不透明度，以及传递 › 不透明度 |
| `dynamicsGlazedFlow`、`dynamicsPressureOpacity`、`dynamicsPressureBleed` | 流量，以及传递 › 流量（压力） |
| `Grain.png`、`grainDepth`、`grainDepthMinimum`、`grainDepthJitter`、`textureScale`、`textureBrightness`、`textureContrast`、`textureApplication`、`textureInverted`、`grainBlendMode` | 纹理（图案 = 纹理图，缩放到最长边 512 px） |
| `Sub01/`（组合笔刷的第二个笔刷） | 双重画笔笔尖 |
| `dynamicsJitterHue/Saturation/Lightness/Darkness`、`jitterSecondary`（或笔画级的对应项）、`dynamicsPressureSecondaryColor` | 颜色动态 |
| `plotSmoothing`、`plotMovingAverageStabilization` | 平滑 |
| `wetEdgesAmount` | 湿边 |
| `blendMode`、`extendedBlend` | 画笔混合模式（“背后”对应 Behind） |
| `stamp` | 单个图章的笔刷：间距放大到不重叠 |

### 近似的地方

Procreate 没有公开笔刷格式的文档，下面这些取值来自第三方解码器的公开整理，是近似而非精确还原：

- **大小**：Procreate 的大小是相对画布的归一化值，文件里没有像素数。这里按“满大小 = 500 px”换算
  （`(minSize + paintSize × (maxSize − minSize)) × 500`），并限制在 250 px 以内；笔刷保存的滑杆位置
  靠近很大上限时（纹理类、勾线类笔刷常见），导入后的大小会偏大，需要自己把大小滑块调小。
- **纹理的尺度**：纹理图在画布上的大小取“笔刷满大小的 25 % × `textureScale` 换算值”。
- **点阵类笔刷**：`plotSpacing` 为 0 的笔刷（勾线、厚涂常见）按 1 % 间距落印，图章很密。

### 不在文件里的东西

很多 Procreate 笔刷只写了 Procreate **自带**形状图或纹理图的名字（`bundledShapePath`、
`bundledGrainPath`，例如 `Brush-Preset-Hard.png`、`Brush-Preset-Canvas.jpg`），图像本身不在
`.brush` 文件里。这些图像是 Procreate 的素材，不能随本应用分发，所以：

- 自带形状 → 用相近硬度的圆头代替（名字含 Hard / Point / Oval 为硬边，Soft 为软边，Oval 再压扁成椭圆）；
- 自带纹理（`Brush-Preset-Blank.png` 除外，它表示没有纹理）→ 用名字相近的程序纹理代替
  （Canvas → 编织，Paper → 纸纹，Dot → 网点，其他 → 噪点）。

导入结果里的 `warnings` 会说明有几支笔刷用了代替品。想让笔刷在 PhotoComfy 里完全还原，可以在
Procreate 里把形状和纹理改成自定义图片后再导出，这样图片就嵌在文件里了。

### 没有对应功能的设置

下面的设置在 PhotoComfy 的画笔模型里没有对应项，导入时保持默认，并在 `warnings` 里按文件汇总一次：

压力锥度（taper）、速度动态、模糊、渐隐（fall-off）、烧边、湿混（稀释 / 载入）、随压力或倾斜变化的颜色、
纹理的移动 / 旋转 / 缩放、3D 材质、Apple Pencil Pro 的笔杆旋转，以及组合笔刷里第二个笔刷自己的纹理、
动态和颜色。

损坏的笔刷会被跳过并在 `warnings` 里报告，同文件里其他笔刷照常导入；一个笔刷都读不出来时整个导入失败，
状态栏给出原因。

## 相关文件

- `crates/io/src/brushset.rs`：读取（ZIP、二进制 / XML 属性列表、`NSKeyedArchiver`）与映射；
  `photocraft_io::brushset::testgen` 为其他 crate 的测试生成 `.brush` / `.brushset` 夹具。
- `crates/engine/src/cmd/preset_import_cmds.rs`：`brush.presets.importBrushset`。
- `crates/ui-egui/src/preset_files_ui.rs`：文件打开、拖放、导入按钮按扩展名分流。
- `apps/photocraft-ios/uitest/brush-import.json`：在模拟器上用真实点击走完整个导入流程的 UiProbe 脚本
  （`PROBE_SEED_DIR=<放有笔刷文件的目录> apps/photocraft-ios/uitest/run.sh <udid> apps/photocraft-ios/uitest/brush-import.json`）。
- 测试：`cargo test -p photocraft-io --lib brushset`、`cargo test -p photocraft-engine --lib preset_import_cmds`、
  `cargo test -p photocraft-ui-egui --lib preset_files_ui`。`brushset::tests::reads_the_real_samples`
  需要 `out/brush-samples/` 里的真实样本，用 `-- --ignored` 运行。

`.brush` / `.brushset` 是 Savage Interactive 的 Procreate 的格式。只导入自己有权使用的笔刷文件；
应用本身不附带任何 Procreate 或第三方的笔刷素材。
