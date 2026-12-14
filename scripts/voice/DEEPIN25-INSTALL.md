# 清风输入法语音版安装指南（Deepin 25）

适用于 Deepin 25 的 x86_64 电脑。版本为 0.137.0-beta.1 voice4，需要 glibc 2.38 及以上。
在终端运行 `uname -m`，确认输出为 `x86_64`。请准备可用的麦克风和网络连接。

本文针对旧版 voice4。新版 Linux 设置将「社区豆包桥接」合并为「原生模式」，无需会话文件。以下菜单名称与安装命令仅适用于 voice4。

**推荐先用社区豆包桥接。** 只需安装清风的 .deb，完成第 1、2 节即可。
两种桥接都会把录音发送到豆包服务，社区桥接使用非官方协议。请避免听写敏感信息。

## 1. 安装清风输入法

将收到的文件放入 `~/Downloads/`，保留原文件名。若下载目录不同，请相应修改命令中的路径。

| 文件 | 用途 |
| --- | --- |
| `windinput_0.137.0~beta.1+deepin25.voice4_amd64.deb` | 必需，约 33 MB，含设置程序、两个语音宿主和 wine_host.exe |
| `DoubaoIME_Installer_1.1.3.7_release.exe` | 仅 Wine 桥接需要，约 307 MB，无需双击运行 |

打开终端，依次执行以下命令。升级前请先结束正在进行的输入。

```bash
sudo apt update
sudo apt install fcitx5 fcitx5-config-qt pulseaudio-utils
sudo apt install "$HOME/Downloads/windinput_0.137.0~beta.1+deepin25.voice4_amd64.deb"
fcitx5 -rd
```

首次安装时，确认系统使用 Fcitx5 输入法框架。运行 `fcitx5-config-qt`，将「清风输入法」添加到当前输入法列表。
保存后注销并重新登录，切换到清风输入法。

## 2. 启用社区豆包桥接并试用

打开「清风输入法设置 → 按键 → 语音输入」，按下表设置并保存。

| 设置项 | 值 |
| --- | --- |
| 启用豆包语音输入 | 开启 |
| 语音输入模式 | 社区豆包桥接 |
| 单独启用社区桥接右 Alt 听写 | 开启 |
| 语音输入快捷键 | Ctrl+Shift+F8 |

点击普通文本框，结束拼音组字并取消选区。单独按住右 Alt，看到「正在听写」后说话，松开后等待文字上屏。
也可按一次 Ctrl+Shift+F8 开始，再按一次结束。按 Esc 取消，单次听写请控制在 60 秒内。

首次使用社区桥接会自动注册设备。如需完全关闭听写，请同时关闭语音输入总开关和社区桥接独立右 Alt 开关。
菜单中的「原生模式（实验性）」需要另外准备授权会话。「云服务（暂未实现）」为灰色占位项。

## 3. 可选安装 Wine 桥接

需要上面的两个文件，建议预留 3 GB 可用空间。已安装 Deepin Wine 11 的电脑可以跳过第一条命令。

```bash
sudo apt install deepin-wine11-stable
sudo apt install xvfb xauth util-linux pulseaudio-utils locales
/opt/deepin-wine11-stable/bin/wine --version
locale -a | grep -i 'zh_CN.utf'
unshare --user --map-root-user --mount --pid --mount-proc --net --fork --kill-child true
```

确认 Wine 版本为 11、能找到中文 UTF-8 区域设置，且最后一条命令无报错。若系统不允许隔离，请使用社区桥接。

用当前桌面用户执行以下命令，**不要加 sudo**。首次初始化只需执行一次。

```bash
/usr/lib/windinput/wind_input_voice_bridge \
  --prepare-installer "$HOME/Downloads/DoubaoIME_Installer_1.1.3.7_release.exe" \
  /usr/lib/windinput/wine_host.exe
```

完成后，在语音输入设置中选择「桥接模式」，保持总开关开启、快捷键已绑定并保存。
按第 2 节的方法听写。首次启动可能较慢，请等到「正在听写」再说话。此模式在松键后一次性提交文字。

## 4. 常见问题

- **右 Alt 没有反应**。在终端切到清风，运行 `fcitx5-remote -n`，应显示 `windinput`。若刚升级，注销并重新登录。
- **没有声音或无法识别**。运行 `pactl get-default-source` 和 `pactl list short sources`。若默认源以 `.monitor` 结尾，请在系统声音设置中选择实际麦克风，确认输入音量条会随说话变化。
- **Wine 初始化提示前缀已存在**。已初始化的电脑可以直接试用。不要删除已有前缀或复制他人的前缀。
- **核对文件**。在下载目录运行下面的命令。两个文件都应显示 OK 或「成功」。只使用社区桥接时可省略第二条校验命令。

```bash
cd "$HOME/Downloads"
echo '2710448fd40495ee85402b2cca30e21d7e4456192062880cfa68e896f4c135ff  windinput_0.137.0~beta.1+deepin25.voice4_amd64.deb' | sha256sum -c -
echo '8307995a62d957f4231e0982438e90d371d0874d6b6988fe28bdb20bdb9a909a  DoubaoIME_Installer_1.1.3.7_release.exe' | sha256sum -c -
```
