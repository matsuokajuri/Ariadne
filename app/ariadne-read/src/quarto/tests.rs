use super::*;

fn plain_of(text: &str) -> Plain {
    let near = |rel: &str| match rel {
        "_part.qmd" => Some("## 引入的\n\n{{< include _part.qmd >}}\n".to_owned()),
        "child.Rmd" => Some("孩子\n".to_owned()),
        _ => None,
    };
    plain(text, &near)
}

#[test]
fn chunks_become_code() {
    let p = plain_of(
        "---\ntitle: \"A ^b^\"\n---\n\n```{r setup, include=FALSE}\nx <- '^a^'\n```\n\n```{python}\n#| label: fig-a\nprint(1)\n```\n\n```{mermaid}\ngraph TD\n```\n\n````{verbatim}\n```{r}\n```\n````\n\n```{=html}\n<b>raw</b>\n```\n\n```{.sql filename=\"a.sql\"}\nselect 1\n```\n\n```{r, child = 'child.Rmd'}\n```\n",
    );
    assert_eq!(p.chunks, 3);
    assert_eq!(p.lost, 0);
    let t = &p.text;
    assert!(t.starts_with("---\ntitle: \"A ^b^\"\n---\n"));
    assert!(t.contains("```r\nx <- '^a^'\n```\n"));
    assert!(t.contains("```python\n#| label: fig-a\nprint(1)\n```\n"));
    assert!(t.contains("```mermaid\ngraph TD\n```\n"));
    assert!(t.contains("````verbatim\n```{r}\n```\n````\n"));
    assert!(t.contains("\n<b>raw</b>\n"));
    assert!(t.contains("```sql\nselect 1\n```\n"));
    assert!(t.contains("\n孩子\n"));
}

#[test]
fn boxes_and_includes() {
    let p = plain_of(
        "::: {.callout-tip title=\"提示\"}\n一\n\n- 二\n:::\n\n:::: {.columns}\n::: {.column width=\"50%\"}\n左\n:::\n::::\n\n{{< include _part.qmd >}}\n{{< include gone.qmd >}}\n{{< video https://a.b/c.mp4 >}}\n",
    );
    let t = &p.text;
    assert!(t.contains("\n> [!TIP]\n> **提示**\n>\n> 一\n> \n> - 二\n\n"));
    assert!(t.contains("\n左\n"));
    assert!(!t.contains(":::"));
    // 自己引入自己，到一定深度就停。
    assert_eq!(t.matches("## 引入的").count(), DEEPEST);
    assert_eq!(p.lost, 2);
    assert!(t.contains("[https://a.b/c.mp4](<https://a.b/c.mp4>)"));
}

#[test]
fn words_of_pandoc() {
    let one = |s: &str| plain_of(s).text.trim_end().to_owned();
    assert_eq!(one("# 标题 {#sec-a .unnumbered}"), "# 标题");
    assert_eq!(
        one("H~2~O 和 x^2^，`a^b^` $a^b^$ ~~删~~"),
        "H<sub>2</sub>O 和 x<sup>2</sup>，`a^b^` $a^b^$ ~~删~~"
    );
    assert_eq!(
        one("[字]{.underline} [普通]{.x} [@ref] {a}"),
        "<u>字</u> 普通 [@ref] {a}"
    );
    assert_eq!(one("见 ![图](a.png){#fig-a}。"), "见 ![图](a.png)。");
    assert_eq!(
        one("![图](a.png){width=50%}"),
        "<img src=\"a.png\" alt=\"图\" width=\"50%\"/><br/>\n*图*"
    );
    assert_eq!(
        one("[站](http://a.b){target=\"_blank\"}"),
        "[站](http://a.b)"
    );
    assert_eq!(one("甲^[注 *一*]"), "甲[^within-1]\n\n[^within-1]: 注 *一*");
    assert_eq!(
        one("\\begin{align*}\na\n\\end{align*}\n后"),
        "$$\n\\begin{align*}\na\n\\end{align*}\n$$\n后"
    );
    assert_eq!(one("$$\na ^b^\n$$ {#eq-a}\n后"), "$$\na ^b^\n$$\n后");
    assert_eq!(
        one("| a | b |\n|---|---|\n| 1 | 2 |\n\n: 表 {#tbl-a}"),
        "| a | b |\n|---|---|\n| 1 | 2 |\n\n表"
    );
}

#[test]
fn tables_drawn_with_lines() {
    let simple = "前\n\nName   Age\n------ ---\n张三    3\n\n后 --- 完";
    let t = plain_of(simple).text;
    assert!(
        t.contains("```text\nName   Age\n------ ---\n张三    3\n```\n"),
        "{t}"
    );
    assert!(t.contains("\n后 --- 完"));
    let grid = "+---+---+\n| a | b |\n+===+===+\n| 1 | 2 |\n+---+---+\n\n后";
    let t = plain_of(grid).text;
    assert!(
        t.contains("```text\n+---+---+\n") && t.contains("\n+---+---+\n```\n\n后"),
        "{t}"
    );
    let multi = "------ -----\nHead   Two\n------ -----\na\n\nb\n------ -----\n\n后";
    let t = plain_of(multi).text;
    assert!(t.contains("b\n------ -----\n```\n\n后"), "{t}");
}

#[test]
fn never_ends_badly() {
    for t in [
        "```{r",
        "```{r}\nx",
        ":::",
        "::: {.callout-note",
        "![",
        "[a]{",
        "^[",
        "$$\na",
        "\\begin{align}\nx",
        "\\",
        "---\na: 1",
        "--- ---",
        "+-",
        "{{<",
        "~",
        "^",
        "[^",
        "![a](b",
    ] {
        plain_of(t);
    }
}
