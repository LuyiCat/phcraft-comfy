# Android 相机 RAW 导入与缩略图修复记录

记录日期：2026-11-30

## 问题

小米平板上的 PhotoComfy 图库无法列出设备媒体，因而相机 RAW 文件无法在「打开文件」的照片选择区域查看或导入，缩略图也无法显示。

## 原因

Android 壳层的 MediaStore 查询、原文件读取和缩略图请求使用了不受该设备支持的集合路径 `content://media/external/files`。小米平板 Android 16 的 MediaProvider 对此返回 `UnsupportedOperationException: Unknown or unsupported URL`。

MediaStore.Files 的集合路径应使用单数 `content://media/external/file`，单项文件路径则在末尾追加媒体 ID。

## 处理方案

在 `apps/photocraft-android/src/gallery.rs` 集中构造集合和单项 URI。`apps/photocraft-android/src/platform.rs` 的媒体查询、`ContentResolver.openInputStream` 原文件读取及 `ContentResolver.loadThumbnail` 缩略图请求共用该实现。图库取得文件内容后，仍由 PhotoCraft 现有导入器处理。

## 验证

| 项目 | 结果 |
| --- | --- |
| 修复前 MediaStore 查询 | 小米平板 Android 16/API 36 复现不支持 URI 异常。 |
| 修复后 MediaStore 查询 | 实机能返回 NEF、ORF 等媒体项目。 |
| 平板图库使用 | 用户确认修复安装后可访问图库且工作正常。 |
| URI 回归测试 | 集合 URI 与单项 URI 用例通过。 |
| Gallery、Files 自动化流程 | 8 项通过，含 RAW 文件行内嵌 JPEG 缩略图测试。 |
| 格式检查 | `cargo fmt --all -- --check` 与 `git diff --check` 通过。 |
| Android Release 构建 | v1.6.1，`versionCode 9`，由 Android Release 工作流使用正式签名密钥构建。 |

## 格式支持范围

图库按 MediaStore 提供的图片 MIME 类型列出文件。已选文件交给现有导入器解码。当前 RAW 解码器支持 DNG、CR2、NEF、ARW、PEF、ORF、RW2、RAF 和 TIFF/EP 数据。CR3 可以识别，但还不能解码。
