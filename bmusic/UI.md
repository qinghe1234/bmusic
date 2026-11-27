# bmusic 界面说明（UI.md）

单文件前端：`bmusic/web/index.html`（约 1430 行，HTML + CSS + JS 全在一个文件里，无构建、无依赖）。
服务端 `bmusic/server.py` 只提供静态页和 JSON 接口，所有交互都在浏览器里完成。

---

## 一、页面结构

```
┌─ header（sticky，毛玻璃）──────────────────────────────┐
│ logo  │ 搜索框 + 粘贴链接 + 排序 + 搜索 │ 路径·打开目录·登录 │
├──────────────────────────────────────────────────────┤
│ meta 行："晴天" 共约 1000 个结果 · 点卡片勾选…          │
│                                                      │
│ grid（auto-fill minmax(230px,1fr)，gap 16）            │
│   card × N（缩略图 / 时长 / 播放量 / 标题 / UP / BVID）│
│                                                      │
│              ┌─ dock（fixed，底部居中悬浮）─┐            │
│              │ player（试听时出现）        │            │
│              │ tasks（下载队列 + 设置项）  │            │
│              └────────────────────────────┘            │
└──────────────────────────────────────────────────────┘
```

- **dock 不占正文空间**：`position:fixed;left:50%;transform:translateX(-50%);bottom:16px`，
  `main` 不加右/下内边距，卡片网格始终全宽，面板浮在信息流之上。
- **收起态**：`.dock.fold` 只留一条「下载队列 3 ▴」胶囊，同样居中对齐。
- `body{padding-bottom:var(--dockspace)}`，由 JS `syncDockSpace()` 实时把面板高度写进 CSS 变量，
  滚到底不会被面板压住。

---

## 二、设计 token

```css
:root{
  /* 底色：三层递进，靠明度区分层次，不靠边框 */
  --bg:#0c0e12; --bg2:#101319;
  --panel:#161a22; --panel2:#1c2129; --panel3:#242b36;
  --line:#252c38; --line2:#3a4250;

  /* 文字：四级，最弱一级也要过 WCAG AA */
  --text:#e4e8ee; --text2:#b0b9c4; --dim:#9aa4b2; --faint:#7a8492;

  /* 强调色：B 站蓝 + 粉，logo 用渐变 */
  --accent:#00a1d6; --accent2:#fb7299;
  --ok:#3fb950; --err:#f85149;

  --r-s:6px; --r-m:10px; --r-l:14px;
  --shadow-sm:0 2px 8px rgba(0,0,0,.25);
  --shadow-md:0 4px 20px rgba(0,0,0,.35);
  --shadow-lg:0 12px 40px rgba(0,0,0,.5);
  --ease:cubic-bezier(.22,.68,0,1);
}
```

字号梯度：logo 18 / 搜索框 13 / 卡片标题 13 / 作者 11 / 时长 10.5 / 面板标题 13 / 面板按钮 11 / meta 12 / 任务名 12 / 任务状态 10.5。

---

## 三、组件与交互

### 1. 结果卡片

| 元素 | 说明 |
|---|---|
| 缩略图 | 走 `GET /api/img?w=320&url=…` 代理（B 站图床有防盗链，直连必 403），`loading="lazy"` |
| ▶ 按钮 | 左上角，hover 才显；点击**试听**，播放中变 ❚❚ 并加蓝色光晕 |
| 时长 | 右下角，黑底毛玻璃 |
| 播放量 | 左下角，8px 小三角 + 数字 |
| 勾选 | 右上角圆形 checkbox，选中变实心 + 蓝边 |
| 标题 | 最多 2 行省略 |
| BVID | 右下角，`--faint`，可用来直接定位视频 |

图标是内联 SVG（`const ICON = {play, pause}`），`fill="currentColor"` 跟随按钮文字色，不额外请求文件。
播放三角做了**光学居中**：按面积质心（x=425.4 / 1024）而不是包围盒中心计算，`transform:translateX(8.457%)`。

### 2. 悬浮下载面板（dock）

```
下载队列          1 进行中 / 3 条   —
艺术家 [留空 = UP 主]     标记 [自动 _SQ/_HQ]
格式 [MP3 320k]  ☑自动识别歌名  ☐另存 cover.jpg
[下载所选 (0)] [🔍 全部识别] [清空已完成]
────────────────────────────────
可爱女人 132K
━━━━━━━━━━━━━━━━━━━━
9.1 MB                              ✏️ 📋
晴天 192K
━━━━━━━━━━━━━━━━━━━━  （灰）
已存在 · 10.3 MB                    ✏️ 📋
```

- 「—」收起，状态写 `localStorage['bmusic.dock.fold']`，刷新保持
- 队列空时显示提示文案，不隐藏面板（方便先设好格式再搜）
- 任务状态：`排队 → 取信息 → 下载音轨 → 转码 → 完成`，进行中每 900ms 轮询
- **编辑期间不重建列表**（`if(!editingId)` 守卫），否则输入框会被轮询冲掉
- 已完成行两个按钮：✏️ 就地编辑、📋 复制宿主机路径

### 3. 试听播放条

出现在面板正上方（`.dock` 里 `player` 在 `tasksWrap` 之前）：

```
[❚❚]  【Hi-Res无损音质】|《晴天》- 周杰伦 -"故事的小黄花"      ━━━━━──  0:01 / 4:29  ✕
      VV音乐局 · 192K · 4:30
```

- 音轨通过 `GET /api/stream` 服务端转发，**透传 Range**，所以能拖进度条
- 服务端缓存音轨地址 20 分钟（`_STREAMS`），同一首重复播放不重复请求 B 站
- 关闭时 `audio.pause(); audio.src=''` 释放连接

### 4. 分 P 选集弹层

标题「选择分 P · 92 个」+ 列表（序号 / 分 P 标题 / 时长）+ 底部「全选 / 全不选 / 添加 / 取消」。
点行即勾选，勾选框边框 `#4d5666` 保证深色下可见。

### 5. 提示条 toast

右下角浮出，2 秒后消失；错误用 `--err` 左边框。

---

## 四、响应式

| 断点 | 变化 |
|---|---|
| ≥1080px | 五列卡片，面板 680px |
| 840–1080px | 四列，面板 680px，header 单行 |
| ≤840px | header 拆两行（logo + 按钮 / 搜索整条），隐藏路径文字，面板 ≤560px |
| ≤720px | 卡片 `minmax(160px,1fr)`，面板宽 `100vw - 24px`，内边距 14px |

窄屏 header 要点：`.searchbar{order:3;flex:1 1 100%}` 让搜索栏独占一行，
`.pathbox{order:2;margin-left:auto}` 让按钮贴右，logo 就不会被挤到第二行。

---

## 五、可访问性

实测对比度（背景 `--panel`，WCAG AA 要求 4.5:1）：

| 元素 | 原值 | 现值 |
|---|---|---|
| 正文 | 15.71 | 15.71 |
| 作者名 | 5.38 | 5.38 |
| BVID | **2.95 ✗** | **4.56 ✓** |
| 空态提示 | **2.95 ✗** | 4.56 |
| 时长 | 21.00 | 21.00 |

修法是整体抬高 `--faint`（`#565e6b → #7a8492`）和 `--dim`（`#7e8896 → #9aa4b2`），
不是为了单个组件打补丁。

按钮文字统一 `text-box: trim-both cap alphabetic; line-height:1`，去掉字体自带的上下空白，
容器再居中，视觉上才真的在中间（否则中文按钮总比图标低 1–2px）。

---

## 六、本地调试

```bash
# 起服务（本地，输出到临时目录，别污染正式库）
BMUSIC_OUT=/tmp/uitest python3 bmusic/server.py

# 改完直接刷新页面，没有构建步骤
```

截图与几何自检（CDP 驱动 headless Edge，脚本在 /tmp 用过即弃）：

```python
# 1440×900 → 2x 截图，顺便打印卡片数 / dock 几何
Page.captureScreenshot({"format": "png"})
Runtime.evaluate("document.querySelectorAll('.card').length")
```

常见校验点：

```js
// 面板是否压住卡片（命中元素应属于 dock）
document.elementFromPoint(500, 700).closest('#dock') !== null
// 收起态是否居中
const d = document.querySelector('#dock').getBoundingClientRect();
Math.abs((d.left + d.right) / 2 - innerWidth / 2) < 1
// 播放态颜色
getComputedStyle(document.querySelector('#pToggle')).backgroundColor  // rgb(0,161,214)
```

---

## 七、回滚

改版前的完整原件备份在同目录：

```bash
cp bmusic/web/index.html.bak-pre-polish bmusic/web/index.html
ssh fn 'cd /opt/bmusic && docker compose up -d --build'
```

> 注意：只 `docker compose up -d` 不会重建镜像，页面还是旧的，**必须带 `--build`**。

---

## 八、变更记录

**2026-11-28 · 全站视觉重做**

- CSS 全量重写，引入 token 体系（原样式散落各种硬编码颜色）
- 对比度整改：`--faint` / `--dim` 提亮，BVID 与空态从 2.95 提升到 4.56
- 设置区勾选框拆出独立一行，修掉与文字错位；「格式」并入同一行，面板头部从 4 行压到 3 行
- 任务行：虚线改细实线、行距收紧、进度条 4px、「已存在」改用灰条 + `已存在 · 10.3 MB`
- 播放态配色从绿色统一成主题蓝 + 蓝色光晕
- 播放条进度条 160 → 200px，hover 加粗
- 分 P 弹层勾选框提亮，行高收紧
- 窄屏（≤840px）header 重排，搜索整条落第二行；面板收窄到 560px
- 播放图标换成用户指定 SVG，并做面积质心光学居中（偏移 8.457%）
- 下载面板改成底部居中悬浮 dock，可收起成胶囊，收起状态持久化
