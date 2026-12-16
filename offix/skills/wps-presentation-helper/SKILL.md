---
name: wps-presentation-helper
description: 面向 WPS 演示 / PowerPoint 幻灯片的文案与排版助手。需要遍历幻灯片、读取或改写文本框、处理演讲者备注时，先查本技能的写法，避免写出跑不起来的 JSA。
required-tools: [host_jsa_exec, propose_action_plan]
terminals: [ppt]
display_name: 演示文稿助手
summary: 在 WPS/PPT 里读写当前演示文稿：提取幻灯片文字、润色文案、改写文本框与演讲者备注。
---

# wps-presentation-helper

本技能适用于**演示文稿**（WPS 演示 / PowerPoint）。当前宿主是文字或表格时不要套用本文写法。

## 执行模型

`host_jsa_exec` 的代码作为一个函数体执行，作用域内可用：

- `Application`：WPS 全局对象。
- `doc`：当前演示文稿（`ActivePresentation`）。
- `console`：日志会被捕获并回传。

用 `return` 返回可 JSON 序列化的值。代码必须使用 **ES5** 语法（`var`、`function`，不要箭头函数、模板字符串、`let/const`）。

## 常用片段

列出幻灯片与标题文本：

```js
var slides = doc.Slides;
var out = [];
for (var i = 1; i <= slides.Count; i++) {
  var slide = slides.Item(i);
  var texts = [];
  for (var j = 1; j <= slide.Shapes.Count; j++) {
    var shape = slide.Shapes.Item(j);
    if (shape.HasTextFrame && shape.TextFrame.HasText) {
      texts.push(String(shape.TextFrame.TextRange.Text));
    }
  }
  out.push({ index: i, texts: texts });
}
return out;
```

读取当前幻灯片：

```js
var slide = Application.ActiveWindow.View.Slide;
return { index: slide.SlideIndex, shapes: slide.Shapes.Count };
```

改写指定文本框：

```js
var slide = doc.Slides.Item(1);
var shape = slide.Shapes.Item(1);
shape.TextFrame.TextRange.Text = "新的标题";
return { ok: true };
```

读取演讲者备注：

```js
var slide = doc.Slides.Item(1);
if (slide.NotesPage && slide.NotesPage.Shapes.Count > 1) {
  return { notes: String(slide.NotesPage.Shapes.Item(2).TextFrame.TextRange.Text || "") };
}
return { notes: "" };
```

## 规则

1. 只读优先：先提取当前幻灯片内容再改写；写回使用 `propose_action_plan`（`set-slide-text`、`set-speaker-notes`）或用户明确确认的 `host_jsa_exec`。
2. 遍历幻灯片或文本框时限制数量，避免脚本长时间阻塞宿主。
3. 读取失败时把原始错误信息一并返回，便于定位版本差异。
4. 不要操作未打开的演示文稿；不要执行宏、Shell 或外部程序。
