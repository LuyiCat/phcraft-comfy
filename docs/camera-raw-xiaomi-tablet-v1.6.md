# PhotoComfy v1.6 小米平板 Camera Raw 修复报告

| 项目 | 记录 |
| --- | --- |
| 验收设备 | 小米平板 `2410CRP4CC`，Android 16，16 GB RAM |
| 验收版本 | PhotoComfy Android v1.6，`versionCode 8` |
| 真机验收 | 已完成，两项原始问题均通过 |
| 修复提交 | [`3d8917b3e`](https://github.com/LuyiCat/phcraft-comfy/commit/3d8917b3e574e257be7fb33fc214d01e17c11517) |

## 1. 低分辨率照片点「确定」后无反馈，调整未应用

**复现方式**　打开低分辨率照片，进入「滤镜 → Camera Raw 滤镜」，调整曝光等可明显改变画面的参数，再用手指点按「确定」。

**成因**　旧版点按「确定」会调用 `commit`，它用 `app.run("filter.cameraRaw", p)?` 执行滤镜。旧引擎通过同步 `Session::edit` 执行编辑，工作集预留和像素处理都会占住本次 UI 更新。命令返回错误时，`?` 会在清除对话框之前提前返回。按钮回调只写入全局 `app.ui.status`，对话框内没有错误提示，也没有在该分支设置 `status_error` 或主动重绘。因此，处理过程中可能没有即时反馈，失败时对话框保持打开、画布也没有滤镜结果。现有记录没有低分辨率样图当时的日志，无法确定那次命令返回的具体错误。[旧版按钮回调](https://github.com/LuyiCat/phcraft-comfy/blob/a9d41081323ce8b9df3f3777b2ec397073cbe349/crates/ui-egui/src/dialogs/camera_raw_ui/controls.rs#L523-L528) · [旧版 commit](https://github.com/LuyiCat/phcraft-comfy/blob/a9d41081323ce8b9df3f3777b2ec397073cbe349/crates/ui-egui/src/dialogs/camera_raw_ui/controls.rs#L51-L77) · [旧版同步编辑](https://github.com/LuyiCat/phcraft-comfy/blob/a9d41081323ce8b9df3f3777b2ec397073cbe349/crates/engine/src/cmd/lens_cmds.rs#L304-L344)

**修复**　Camera Raw 改走 `jobs::edit_job`。启用后台任务时，滤镜在文档副本上运行，任务成功后再把结果提交回文档并生成一条撤销记录。确认阶段同步返回的错误写入 `commit_error`，显示在对话框底部，同时设置状态错误标记并请求重绘。再次调整参数会清掉旧错误。[Camera Raw 派发编辑任务](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/engine/src/cmd/lens_cmds.rs#L313-L368) · [后台计算与回写](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/engine/src/jobs.rs#L767-L803) · [修改参数时清除错误](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/ui-egui/src/dialogs/camera_raw_ui/controls.rs#L477-L483) · [对话框内渲染错误](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/ui-egui/src/dialogs/camera_raw_ui/controls.rs#L512-L517) · [确定按钮的错误处理](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/ui-egui/src/dialogs/camera_raw_ui/controls.rs#L537-L545)

## 2. 高分辨率照片应用不稳定，退出后提示内存不足

**复现方式**　打开高分辨率照片，进入 Camera Raw 并调整参数。点「确定」后如果没有明显反馈，退出对话框并观察内存提示。

**成因**　旧版预览用绘制尺寸与缩小预览的像素尺寸决定是否启动高清任务。小米平板在适应窗口时也可能超过这个阈值。旧版在关闭对话框时设置取消标记，但工作线程只在整次高清计算前后检查标记，已开始的计算会继续占用内存，可能与滤镜应用重叠。旧版应用路径另外按文档面积固定预留 `64 B/像素`，计算时再读取整块浮点 RGBA（`16 B/像素`）。有选区时，混合还会持有原图、滤镜结果与混合输出的整区域缓冲。应用的工作内存检查会结合进程驻留内存和并发预留判断是否拒绝处理，因此设备标称 16 GB RAM 不等于该操作可用的工作内存。旧版没有保留现场日志，无法确定退出后看到的提示由哪次内存检查触发。[旧版高清预览触发条件](https://github.com/LuyiCat/phcraft-comfy/blob/a9d41081323ce8b9df3f3777b2ec397073cbe349/crates/ui-egui/src/dialogs/camera_raw_ui/controls.rs#L314-L319) · [旧版销毁时设置取消标记](https://github.com/LuyiCat/phcraft-comfy/blob/a9d41081323ce8b9df3f3777b2ec397073cbe349/crates/ui-egui/src/dialogs/camera_raw_detail_ui.rs#L42-L45) · [旧版工作线程的取消检查](https://github.com/LuyiCat/phcraft-comfy/blob/a9d41081323ce8b9df3f3777b2ec397073cbe349/crates/ui-egui/src/dialogs/camera_raw_detail_ui.rs#L117-L131) · [旧版整区域 RGBA](https://github.com/LuyiCat/phcraft-comfy/blob/a9d41081323ce8b9df3f3777b2ec397073cbe349/crates/engine/src/cmd/lens_cmds.rs#L175-L204) · [旧版选区混合](https://github.com/LuyiCat/phcraft-comfy/blob/a9d41081323ce8b9df3f3777b2ec397073cbe349/crates/engine/src/cmd/lens_cmds.rs#L230-L256) · [旧版固定预留](https://github.com/LuyiCat/phcraft-comfy/blob/a9d41081323ce8b9df3f3777b2ec397073cbe349/crates/engine/src/cmd/lens_cmds.rs#L304-L307) · [应用工作内存检查](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/raster/src/memory.rs#L141-L163)

**修复**

- Android 在适应窗口时继续使用缩小预览。显式放大到至少 100%，且画面需要更多像素时，才会发起高清预览。对话框销毁时取消任务并丢弃已取消任务的结果。已进入不可中断计算阶段的任务允许结束该阶段，分条处理会在条带边界检查取消。沿用已有的高清预览串行机制，避免旧任务和下一次高清预览的峰值叠加。[Android 高清预览条件](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/ui-egui/src/dialogs/camera_raw_ui/controls.rs#L316-L322) · [销毁时取消任务](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/ui-egui/src/dialogs/camera_raw_detail_ui.rs#L42-L50) · [取消检查与预览串行执行](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/ui-egui/src/dialogs/camera_raw_detail_ui.rs#L117-L142)
- Camera Raw 改按处理区域、输出瓦片和启用算法的临时缓冲估算工作集。可独立计算的调整分条读取、处理、写回，复用条带缓冲。依赖邻域或全局统计的调整仍在整区域上计算，以保持算法结果。像素缓冲预留和瓦片写入的错误会返回到调用方。[Camera Raw 的工作集估算与分条处理](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/engine/src/cmd/lens_cmds.rs#L176-L231) · [分条处理的资格判断](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/algo/src/camera_raw/per_pixel.rs#L188-L198) · [各处理阶段的临时内存估算](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/algo/src/camera_raw.rs#L676-L707)
- 有选区时，按瓦片读取原图、滤镜结果和选区覆盖率，在当前瓦片内混合后写回。这样避免为选区混合额外保留三份整区域浮点数据。[选区按瓦片混合](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/engine/src/cmd/lens_cmds.rs#L238-L267)

## 验收记录

| 场景 | 结果 |
| --- | --- |
| 低分辨率照片调整曝光后点「确定」 | 真机验收通过，确认后滤镜应用到画布 |
| 高分辨率照片应用 Camera Raw 并退出 | 真机验收通过，原有无反馈和退出后提示内存不足的问题未复现 |
| 正式包覆盖安装和冷启动 | APK 签名与 SHA-256 校验通过，小米平板显示 `1.6`（`versionCode 8`） |

真机功能结论依据本次验收反馈。原始样图尺寸、图层配置、滑块参数与峰值内存未随验收反馈提供。自动化覆盖包括手指点按确认后检查文档像素、约 15 MP 文档的后台应用、跨条带边界的处理一致性，以及超大稀疏图像保留缩小预览。[触摸与 3,000 × 5,000 文档用例](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/ui-egui/src/camera_raw_tap_tests.rs#L81-L155) · [跨条带边界用例](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/engine/src/cmd/lens_cmds.rs#L734-L753) · [超大稀疏图像预览用例](https://github.com/LuyiCat/phcraft-comfy/blob/3d8917b3e574e257be7fb33fc214d01e17c11517/crates/ui-egui/src/dialogs/camera_raw_detail_ui.rs#L582-L591)

[GitHub Release v1.6](https://github.com/LuyiCat/phcraft-comfy/releases/tag/v1.6)
