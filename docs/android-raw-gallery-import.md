# Android 相机 RAW 导入与缩略图修复记录

记录日期：2026-11-30

## 问题

小米平板的 PhotoComfy「打开文件」图库无法正常列出设备照片，因此 NEF、ORF 等相机 RAW 文件看不到，也无法从图库点选导入。图库缩略图同样没有机会加载。

## 原因

Android 壳层的 MediaStore 查询、文件读取和缩略图请求都使用了错误的集合 URI：

```text
content://media/external/files
```

小米平板 Android 16 的 MediaProvider 不接受这个复数路径，查询抛出 `UnsupportedOperationException: Unknown or unsupported URL`。读取文件与请求缩略图也沿用了相同错误路径。

MediaStore.Files 的集合 URI 应为单数 `file`：

```text
content://media/external/file
```

## 处理方案

在 `apps/photocraft-android/src/gallery.rs` 集中生成 MediaStore.Files URI，并让 `apps/photocraft-android/src/platform.rs` 的列表查询、`ContentResolver.openInputStream` 文件读取和 `ContentResolver.loadThumbnail` 缩略图请求共用该 URI。

图库选中项目后仍按原有流程读取原始文件字节并交给 PhotoCraft 的导入器。该修复解决 Android 媒体库访问问题，不改变 RAW 解码算法或其格式支持范围。

## 测试记录

| 测试 | 结果 |
| --- | --- |
| 小米平板修复前复现 | 通过。Android 16/API 36 的 MediaProvider 对复数 URI 返回不支持异常。 |
| 小米平板 MediaStore 单数 URI 查询 | 通过。设备媒体库能返回 NEF 与 ORF 项目。 |
| URI 构造回归测试 | 通过。覆盖集合 URI 与单项 URI。 |
| Gallery、Files 自动化流程 | 通过。8 项测试通过，包含 RAW 行嵌入 JPEG 缩略图用例。 |
| `cargo fmt --all -- --check` 与 `git diff --check` | 通过。 |
| Android Release APK 构建 | 通过。生成 `out/android/PhotoComfy.apk`，`versionCode` 为 9。 |
| 修复版安装及实机点选导入 | 尚未完成。小米系统返回 `INSTALL_FAILED_USER_RESTRICTED`。后续核对时，包管理器已找不到 `com.photocomfy.app`，`/sdcard/Android/data/com.photocomfy.app` 目录也不存在。 |

没有执行卸载命令，也没有修改平板的安全设置。旧版应用及其内部数据当前是否可恢复尚未确认。需先确认平板数据状态并允许安装修复版，再在 PhotoComfy 中检查 NEF、ORF 的列表显示、缩略图和实际打开结果，之后补全实机验收结论。

## 格式支持范围

图库按 MediaStore 返回的图片 MIME 类型列出项目。选中的文件由现有导入器解码。项目 RAW 解码器可处理其已支持的 DNG、CR2、NEF、ARW、PEF、ORF、RW2、RAF 和 TIFF/EP 数据。CR3 目前只能识别，解码器尚未实现，导入 CR3 仍会报告不支持。
