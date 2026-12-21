# 第三方组件与许可说明

本项目自身代码采用 **MIT + NO ANTHROPIC License (MITNA-1.0)**（见根目录 `LICENSE`）。
但项目随附的第三方可执行文件、动态库及其源码不受 MITNA-1.0 重新授权，仍适用各自的上游许可证。
再分发本项目（尤其是带 `src-tauri/resources/scrcpy/` 的 Release 包）时，请保留本说明及上游许可证要求。

## 随包分发的二进制（`src-tauri/resources/scrcpy/`）

以下文件取自上游发布包，未做修改：

| 组件 | 版本 | 许可证 | 上游 |
| --- | --- | --- | --- |
| `scrcpy.exe`、`scrcpy-server` | scrcpy 2.7 | Apache-2.0 | <https://github.com/Genymobile/scrcpy> |
| `adb.exe`、`AdbWinApi.dll`、`AdbWinUsbApi.dll` | Android SDK Platform-Tools 35.0.0 | Apache-2.0 | <https://developer.android.com/tools/releases/platform-tools> |
| `SDL2.dll` | SDL 2.30.7 | zlib License | <https://www.libsdl.org/> |
| `avcodec-61.dll`、`avformat-61.dll`、`avutil-59.dll`、`swresample-5.dll` | FFmpeg 7.x 系列（scrcpy 构建） | LGPL-2.1+ / GPL（取决于构建配置） | <https://ffmpeg.org/> |
| `libusb-1.0.dll` | libusb 1.0.27 | LGPL-2.1+ | <https://libusb.info/> |

> 具体许可证全文与版权声明请以上游发布包为准；如需替换/升级这些二进制，请保持文件名与目录结构不变，或同步调整 `src-tauri/src/paths.rs`。

## Rust / 前端依赖

- Rust crates 的版本与来源见 `src-tauri/Cargo.lock`，均按其自身许可证分发（主要为 MIT / Apache-2.0）。
- 前端 npm 包见 `pnpm-lock.yaml`，均按其自身许可证分发（主要为 MIT）。
- 构建产物中会静态链接部分 Rust 依赖；其许可证不影响本项目代码的 MITNA-1.0 授权，但再分发二进制时仍需遵守对应许可证的声明要求。

## 图标

`src-tauri/icons/` 下的图标为本项目自制资源。
