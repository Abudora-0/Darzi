<p align="center">
  <img src="../../src-tauri/icons/128x128.png" width="96" alt="Darzi">
</p>

<h1 align="center">Darzi</h1>

<p align="center">在自己的电脑上剪切、合并、转换和录制视频。</p>

<p align="center">
  <a href="https://darzi-video.vercel.app">网站</a> |
  <a href="https://darzi-video.vercel.app/download">下载</a> |
  <a href="https://darzi-video.vercel.app/docs">使用指南</a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-1.3.0-0b6a60" alt="">
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-271a15" alt="">
  <img src="https://img.shields.io/badge/license-PolyForm%20Noncommercial-0b6a60" alt="">
</p>

<p align="center">
  <a href="../../README.md">English</a> |
  <a href="README.ur.md">اردو</a> |
  <a href="README.hi.md">हिन्दी</a> |
  <a href="README.es.md">Español</a> |
  <b>简体中文</b> |
  <a href="README.ar.md">العربية</a> |
  <a href="README.fr.md">Français</a> |
  <a href="README.pt-BR.md">Português</a>
</p>

Darzi 在乌尔都语中是“裁缝”的意思。它离线运行，不需要账号，也从不改动原文件。

## 能做什么

- 剪切：分段保存或合并保存，可以快速剪切，也可以精确到帧，还能跳过静音部分，或按场景分段。
- 合并：把不同尺寸和格式的片段和照片合成一个视频，可加转场和背景音乐。
- 转换：视频、音频、图片、PDF 和 Office 文件。还能裁剪画面、添加文字和字幕。
- 录制：整个屏幕、一个窗口或一个区域，并可保存刚刚过去的片段。

## 工作原理

<p align="center">
  <img src="../../docs/images/how-it-works.svg" alt="Darzi: 工作原理">
</p>

1. Darzi 读取文件，只提供对它有效的选项。
2. FFmpeg 在临时文件夹中完成工作。
3. 结果通过检查后才会得到正式名称，因此不会覆盖任何文件。

## 安装

[下载安装程序并运行](https://darzi-video.vercel.app/download)。安装程序没有代码签名，首次运行时 Windows SmartScreen 可能会提示。请选择**更多信息**，再选择**仍要运行**。

## 更多

- 这是简短版本。完整说明和编译方法请看[英文 README](../../README.md)。
- 欢迎报告问题和提出建议：[CONTRIBUTING](../../CONTRIBUTING.md)
- 许可证：[PolyForm Noncommercial 1.0.0](../../LICENSE)（仅限非商业用途）
