# CSTool POV —— CS2 阵亡自动看职业哥第一视角（POV）

一个只有几百 KB 的 Windows 小工具：**你在 CS2 里阵亡后，自动切出浏览器播放“当前地图 + 你想学的职业哥”B 站 POV 教学；下一回合开始时自动暂停视频并切回游戏。**

- **自动识别你正在打哪张图**：排进 Mirage 自动看 Mirage 的 POV，换到 Inferno 自动切 Inferno 的视频。
- **同一局不重复开网页**：同一张图每次阵亡，直接续播刚才的视频进度；新回合买枪时自动暂停，不吵游戏声音。
- **零常驻性能损耗**：设置界面跑在浏览器里，开打前关掉网页，后台几乎不占 CPU 和内存。
- **安全不封号**：只接收 CS2 官方提供的游戏状态信息（GSI），**不读取游戏内存、不注入游戏进程**。

---

## 零基础 3 步上手教程

### 准备：下载软件
前往本仓库右上角 / 右侧的 **Releases**（或 **Actions** 最新构建产物），下载 `cstool.exe`，放到电脑任意文件夹即可，无需安装。

### 第 1 步：启动软件，连上 CS2
1. 双击运行 **`cstool.exe`**，电脑右下角托盘会出现软件图标，同时浏览器会自动打开设置页面 `http://127.0.0.1:3210/`。
2. **第一次使用请重启一次 CS2**（软件会自动把连接配置写入 CS2 文件夹，游戏只在启动时读取一次）。

### 第 2 步：选好你想学的选手
在打开的网页控制台 `http://127.0.0.1:3210/` 左侧「切屏设置」中：
1. **切屏模式**：点 `阵亡自动切出`
2. **阵亡后打开**：选 `POV 自动匹配（推荐）`
3. **想学的选手**：输入或从下拉中选你想看的职业哥（例如 `donk`、`m0NESY`、`ZywOo`、`NiKo`、`ropz` 等）
4. **地图**：保持默认的 **`自动跟随 CS2 当前地图`**
5. **附加动作**：选 `切出时播放，切回时自动暂停（推荐）`
6. 点击 **`保存设置`**，页面顶部三个步骤都变绿就说明准备好了。然后**直接关掉这个网页标签就行**（不影响后台运行，打游戏不掉帧）。

> 软件内置了一份样例片单可直接体验；想要几百部完整视频，看下面👇怎么一键扩充片单。

### 第 3 步：直接进游戏开打
- **你阵亡后**（默认等待 4 秒看完死亡回放）→ 自动切出浏览器播放该地图的职业哥 POV。
- **下一回合开始** → 自动暂停视频并切回 CS2。
- 想换一部视频看？左键点右下角托盘图标打开控制台 → 点 **「换下一部」**；在片单里点 **「锁定播放」** 可以固定看某一部。

---

## 怎么扩充片单（全量导入 LIM-CS POV / 加入任意其他选手）

### 方法 A：在网页里手动加视频（纯点鼠标，无需敲命令）
打开 `http://127.0.0.1:3210/`，在左侧 **「手动添加视频」** 中粘贴任意 B 站视频链接、填上选手名和地图，点 **「添加到片单」** 即可。想加哪位选手、哪位 UP 主的视频都可以。

### 方法 B：一键导入 B 站 UP「LIM-CS POV」的全部视频（推荐）
> B 站会拦截未登录的批量请求，所以这里借用你**浏览器里已经登录的 B 站账号**拉一次视频列表。全程复制粘贴 3 条命令，约 1 分钟。

**① 先确认：** 用平时的浏览器（Chrome / Edge / Safari / Firefox）登录一次 [bilibili.com](https://www.bilibili.com)。

**② 安装下载工具 `yt-dlp`（只需装一次）：**

| 系统 | 打开哪里 | 输入 |
| :--- | :--- | :--- |
| Windows | 开始菜单搜「PowerShell」 | `pip install yt-dlp` |
| macOS | 启动台搜「终端」 | `brew install yt-dlp` |

> 没有 `pip`？先去 [python.org](https://www.python.org/downloads/) 安装 Python，安装时勾选 **Add Python to PATH**。

**③ 进入本软件所在的文件夹，依次运行下面两条命令：**

```bash
yt-dlp --cookies-from-browser chrome --flat-playlist -J "https://space.bilibili.com/372881010/video" > videos.json
python3 tools/sync_pov_catalog.py --from-json videos.json --output pov_catalog.json
```

- 第一条里的 `chrome` 换成你实际登录 B 站的浏览器：`edge` / `safari` / `firefox`。
- Windows 上如果提示找不到 `python3`，把第二条开头改成 `python`。
- 运行完会显示「共 xxx 部视频、热门选手 Top 10、地图分布」，说明已经按选手和地图自动分好类。
- 想加入默认名单以外的选手：在第二条末尾加上 `--extra-players "选手A,选手B"`。

**④ 导入软件：** 打开 `http://127.0.0.1:3210/`，把生成的 **`pov_catalog.json`** 拖进左下角「导入全量片单」框里即可，马上生效。

> 以后 UP 主更新了新视频，重新跑一遍第 ③、④ 步就行。

<details>
<summary>进阶：不装 yt-dlp，直接用 Cookie 抓取</summary>

浏览器登录 B 站后按 `F12` → Network → 刷新页面 → 任选一条 `api.bilibili.com` 请求 → 复制请求头里的 `SESSDATA=...; buvid3=...`，然后运行（默认自动翻完所有页）：

```bash
python3 tools/sync_pov_catalog.py --mid 372881010 --cookie "SESSDATA=你的值; buvid3=你的值" --output pov_catalog.json
```

Cookie 等同于你的登录凭证，**不要发给任何人或提交到 GitHub**。
</details>

---

## 常见问题（FAQ）

**Q1：为什么首次打开 B 站视频没有自动播放声音？**
浏览器默认禁止网页一打开就自动出声。只需要在 Edge / Chrome 地址栏左侧点小锁图标（网站权限）→ 把 **声音** 设为 **允许**，之后每次切出来都会自动播放，切回游戏自动暂停。

**Q2：用这个软件会被 VAC 或平台封号吗？**
不会。它用的是 Valve 官方自带的 Game State Integration（GSI）本地状态通知机制（和赛场直播 HUD、外设灯效联动是同一套官方接口），不读内存、不改文件、不模拟任何游戏操作。

**Q3：打游戏的时候网页要一直开着吗？**
**不用！** 设置保存好之后直接关掉控制台网页。软件在托盘里只有几百 KB，对 FPS 几乎零影响。

---

<details>
<summary>开发者与源码构建说明（普通用户可忽略）</summary>

- **Windows 打包 `.exe`**：推送到 GitHub 后，[build-windows.yml](.github/workflows/build-windows.yml) 会自动在 `windows-latest` 上编译上传 `cstool.exe`；或本机安装 Rust MSVC 工具链运行 `cargo build --release`。
- **macOS / Linux 预览控制台**：
  ```bash
  cargo run --example console_preview
  ```
- **运行单元测试**：
  ```bash
  cargo test
  python3 -m unittest discover -s tools -v
  ```
- **开源许可**：本项目遵循 GPL-3.0 协议。切屏逻辑移植自 [CS2Toolkit](https://github.com/thok404/CS2Toolkit)（原作者 Moon4Quartz / [clover-233](https://github.com/clover-233/CS2Toolkit)），本项目为独立衍生作品，问题请勿反馈给原作者。

</details>
