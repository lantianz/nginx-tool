//! Byte spans always refer to the original UTF-8 document. Never regenerate unrelated directives.
use anyhow::{Result, bail, ensure};
use std::ops::Range;

const BEGIN: &str = "# nginx-config-manager managed-disabled-server begin";
const END: &str = "# nginx-config-manager managed-disabled-server end";

#[derive(Debug)]
struct Node {
    span: Range<usize>,
    head: String,
    open: Option<usize>,
    depth: usize,
}

// Tokenize only structural characters. Nginx itself remains the authority on syntax.
fn scan(s: &str) -> Result<Vec<Node>> {
    let mut nodes: Vec<Node> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut start = None;
    let mut head = String::new();
    let mut chars = s.char_indices().peekable();
    let mut quote = None;
    while let Some((at, ch)) = chars.next() {
        if ch == '\\' {
            start.get_or_insert(at);
            head.push(ch);
            if let Some((_, c)) = chars.next() {
                head.push(c);
            }
        } else if let Some(q) = quote {
            head.push(ch);
            if q == ch {
                quote = None;
            }
        } else if ch == '#' && (start.is_none() || head.ends_with(char::is_whitespace)) {
            let end = s[at..].find('\n').map_or(s.len(), |n| at + n);
            if s[at..end].trim_end() == BEGIN && start.is_none() {
                let mut stop = None;
                for (i, c) in chars.by_ref() {
                    if c == '#' && s[i..].starts_with(END) {
                        let line = &s[s[..i].rfind('\n').map_or(0, |x| x + 1)..];
                        if line.lines().next().unwrap_or("").trim() == END {
                            stop = Some(i + END.len());
                            break;
                        }
                    }
                }
                let stop = stop.ok_or_else(|| anyhow::anyhow!("停用的 Server 缺少结束标记"))?;
                while chars.peek().is_some_and(|(i, _)| *i < stop) {
                    chars.next();
                }
                nodes.push(Node {
                    span: at..stop,
                    head: BEGIN.into(),
                    open: None,
                    depth: stack.len(),
                });
            } else {
                while chars.peek().is_some_and(|(i, _)| *i < end) {
                    chars.next();
                }
            }
        } else if ch == '{' && head.ends_with('$') {
            head.push(ch);
            for (_, c) in chars.by_ref() {
                head.push(c);
                if c == '}' {
                    break;
                }
            }
        } else if matches!(ch, '{' | ';') {
            let Some(first) = start.take() else {
                bail!("第 {} 行缺少指令", line(s, at))
            };
            nodes.push(Node {
                span: first..at + 1,
                head: head.trim().into(),
                open: (ch == '{').then_some(at),
                depth: stack.len(),
            });
            head.clear();
            if ch == '{' {
                stack.push(nodes.len() - 1);
            }
        } else if ch == '}' {
            ensure!(start.is_none(), "第 {} 行之前可能缺少分号", line(s, at));
            let index = stack
                .pop()
                .ok_or_else(|| anyhow::anyhow!("第 {} 行有多余的右括号", line(s, at)))?;
            nodes[index].span.end = at + 1;
        } else if !(start.is_none() && (ch.is_whitespace() || ch == '\u{feff}')) {
            start.get_or_insert(at);
            if matches!(ch, '\'' | '"') {
                quote = Some(ch);
            }
            head.push(ch);
        }
    }
    ensure!(
        stack.is_empty() && start.is_none() && quote.is_none(),
        "配置有未闭合的块、引号或缺少分号"
    );
    Ok(nodes)
}

fn line(s: &str, at: usize) -> usize {
    s[..at].bytes().filter(|b| *b == b'\n').count() + 1
}
pub fn newline(s: &str) -> &'static str {
    if s.contains("\r\n") { "\r\n" } else { "\n" }
}
pub fn normalize(s: &str, eol: &str) -> String {
    s.replace("\r\n", "\n").replace('\n', eol)
}

#[derive(Debug)]
pub struct Server {
    pub span: Range<usize>,
    pub lines: (usize, usize),
    pub enabled: bool,
    pub text: String,
    pub category: String,
    pub names: Vec<String>,
    pub listen: Vec<String>,
    pub locations: Vec<(String, Range<usize>)>,
}

impl Server {
    fn read(text: String, enabled: bool) -> Result<Self> {
        let nodes = scan(&text)?;
        let Some(root) = nodes.first() else {
            bail!("请填写 Server 块")
        };
        ensure!(
            root.head == "server"
                && root.open.is_some()
                && nodes.iter().filter(|n| n.depth == 0).count() == 1,
            "每次只能编辑一个完整的 server 块"
        );
        ensure!(
            text[..root.span.start].trim().is_empty() && text[root.span.end..].trim().is_empty(),
            "请将注释放在 Server 块内"
        );
        let mut names = vec![];
        let mut listen = vec![];
        let mut locations = vec![];
        for node in nodes.iter().skip(1) {
            let mut parts = node.head.splitn(2, char::is_whitespace);
            let command = parts.next().unwrap_or_default();
            let value = parts.next().unwrap_or_default().trim().to_string();
            match command {
                "listen" if node.depth == 1 => listen.push(value),
                "server_name" if node.depth == 1 => names.push(value),
                "location" if node.open.is_some() => locations.push((value, node.span.clone())),
                _ => {}
            }
        }
        let category = text[root.open.unwrap() + 1..]
            .lines()
            .find(|s| !s.trim().is_empty())
            .and_then(|s| s.trim().strip_prefix('#'))
            .unwrap_or("")
            .trim()
            .to_owned();
        Ok(Self {
            span: 0..text.len(),
            lines: (1, text.lines().count()),
            enabled,
            text,
            category,
            names,
            listen,
            locations,
        })
    }

    pub fn matches(&self, mode: usize, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        q.is_empty()
            || match mode {
                1 => self.listen.iter().any(|v| {
                    let addr = v.split_whitespace().next().unwrap_or("");
                    !addr.starts_with("unix:")
                        && addr.rsplit(':').next() == Some(&q)
                        && q.parse::<u16>().is_ok()
                }),
                2 => self
                    .locations
                    .iter()
                    .any(|(v, _)| v.to_lowercase().contains(&q)),
                _ => self.text.to_lowercase().contains(&q),
            }
    }

    pub fn label(&self) -> String {
        if !self.category.is_empty() {
            self.category.clone()
        } else if !self.names.is_empty() {
            self.names.join(", ")
        } else {
            format!("Server · 行 {}", self.lines.0)
        }
    }
}

#[derive(Debug)]
pub struct Document {
    pub source: String,
    pub servers: Vec<Server>,
    http_end: Option<usize>,
}

pub enum Edit {
    Save {
        index: Option<usize>,
        text: String,
        category: String,
    },
    Toggle(usize),
    Delete(usize),
    Format,
}

fn uncomment(s: &str) -> Result<String> {
    let mut rows = Vec::new();
    for row in s.lines().skip(1).take_while(|row| row.trim() != END) {
        let body = row
            .trim_start()
            .strip_prefix('#')
            .ok_or_else(|| anyhow::anyhow!("停用标记内有未注释的行，已取消操作"))?;
        rows.push(body.strip_prefix(' ').unwrap_or(body));
    }
    Ok(rows.join(newline(s)))
}

fn comment(s: &str, eol: &str) -> String {
    let mut result = format!("{BEGIN}{eol}");
    for row in s.lines() {
        result.push('#');
        if !row.is_empty() {
            result.push(' ');
            result.push_str(row);
        }
        result.push_str(eol);
    }
    result.push_str(END);
    result
}

fn categorized(s: &str, category: &str) -> Result<String> {
    let server = Server::read(s.to_owned(), true)?;
    let category = category.trim();
    ensure!(!category.contains(['\n', '\r']), "分类必须为单行");
    if server.category == category {
        return Ok(s.into());
    }
    let open = scan(s)?[0].open.unwrap() + 1;
    let rest = &s[open..];
    let first = open + rest.len() - rest.trim_start().len();
    let eol = newline(s);
    let mut result = s.to_owned();
    if s[first..].starts_with('#') {
        let end = s[first..].find('\n').map_or(s.len(), |i| first + i + 1);
        if category.is_empty() {
            let start = s[..first].rfind('\n').map_or(first, |n| (n + 1).max(open));
            result.replace_range(start..end, if start == open { eol } else { "" });
            return Ok(result);
        }
        let new = format!("# {category}{eol}");
        result.replace_range(first..end, &new);
    } else {
        result.insert_str(
            open,
            &format!(
                "{eol}    # {category}{}",
                if rest.trim_start_matches(' ').starts_with(['\r', '\n']) {
                    ""
                } else {
                    eol
                }
            ),
        );
    }
    Ok(result)
}

impl Document {
    pub fn parse(source: String) -> Result<Self> {
        ensure!(!source.contains('\0'), "配置包含空字符，请检查文件编码");
        let mut servers = vec![];
        let mut http_end = None;
        let mut pos = 0;
        let mut number = 1;
        for n in scan(&source)? {
            if n.head == "http" && n.depth == 0 && n.open.is_some() {
                http_end = Some(n.span.end - 1);
            }
            let enabled = n.head != BEGIN;
            if enabled && (n.head != "server" || n.open.is_none()) {
                continue;
            }
            if n.span.start < pos {
                continue;
            }
            let raw = &source[n.span.clone()];
            let text = if enabled {
                raw.to_owned()
            } else {
                uncomment(raw)?
            };
            let mut server = Server::read(text, enabled)?;
            number += line(&source[pos..], n.span.start - pos) - 1;
            let last = number + raw.lines().count().saturating_sub(1);
            server.lines = (number, last);
            pos = n.span.end;
            number = last;
            server.span = n.span;
            servers.push(server);
        }
        Ok(Self {
            source,
            servers,
            http_end,
        })
    }

    pub fn editor_text(&self, server: &Server) -> String {
        let prefix = self.source[..server.span.start]
            .rsplit('\n')
            .next()
            .unwrap_or("");
        if prefix.trim().is_empty() {
            format!("{prefix}{}", server.text)
        } else {
            server.text.clone()
        }
    }

    pub fn change(&self, edit: Edit) -> Result<(Self, Option<usize>)> {
        let mut result = self.source.clone();
        let eol = newline(&result);
        let find = |i: usize| {
            self.servers
                .get(i)
                .ok_or_else(|| anyhow::anyhow!("请重新选择 Server"))
        };
        let index = match edit {
            Edit::Save {
                index,
                text,
                category,
            } => {
                let text = categorized(&normalize(text.trim(), eol), &category)?;
                if let Some(i) = index {
                    let old = find(i)?;
                    let new = if old.enabled {
                        text
                    } else {
                        comment(&text, eol)
                    };
                    result.replace_range(old.span.clone(), &new);
                    Some(i)
                } else {
                    let at = self
                        .http_end
                        .ok_or_else(|| anyhow::anyhow!("主文件没有 http 块，无法自动插入"))?;
                    result.insert_str(at, &format!("{eol}{}{eol}", indent(&text, 1)?));
                    Some(self.servers.iter().filter(|s| s.span.start < at).count())
                }
            }
            Edit::Toggle(i) => {
                let old = find(i)?;
                let mut new = if old.enabled {
                    comment(&old.text, eol)
                } else {
                    old.text.clone()
                };
                if old.enabled
                    && !result[old.span.end..]
                        .split('\n')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .is_empty()
                {
                    new.push_str(eol);
                }
                if old.enabled
                    && !result[..old.span.start]
                        .rsplit('\n')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .is_empty()
                {
                    new.insert_str(0, eol);
                }
                result.replace_range(old.span.clone(), &new);
                Some(i)
            }
            Edit::Delete(i) => {
                result.replace_range(find(i)?.span.clone(), "");
                Some(i)
            }
            Edit::Format => {
                result = indent(&self.source, 0)?;
                None
            }
        };
        ensure!(result != self.source, "配置内容没有变化");
        Ok((Self::parse(result)?, index))
    }
}

// Only adjust structural indentation. Preserve embedded strings and disabled source verbatim.
pub fn indent(s: &str, base: usize) -> Result<String> {
    let nodes = scan(s)?;
    let mut events = Vec::new();
    for n in nodes {
        if let Some(at) = n.open {
            events.push((at, 1i32));
            events.push((n.span.end - 1, -1));
        }
    }
    events.sort_unstable();
    let mut events = events.into_iter().peekable();
    let mut out = String::new();
    let mut depth = base as i32;
    let mut pos = 0;
    let mut disabled = false;
    let mut quote = None;
    for row in s.split_inclusive('\n') {
        let value = row.trim_start_matches([' ', '\t']);
        let keep = disabled || quote.is_some() || row.starts_with('\u{feff}');
        disabled = (disabled || value.trim() == BEGIN) && value.trim() != END;
        if keep || disabled || value.trim().is_empty() {
            out.push_str(row);
        } else {
            let level = (depth - i32::from(value.starts_with('}'))).max(0) as usize;
            ensure!(level <= 256, "嵌套层级过深");
            out.push_str(&"    ".repeat(level));
            out.push_str(value);
        }
        let mut chars = row.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                chars.next();
            } else if quote == Some(c) {
                quote = None;
            } else if quote.is_none() && c == '#' {
                break;
            } else if quote.is_none() && matches!(c, '\'' | '"') {
                quote = Some(c);
            }
        }
        pos += row.len();
        while events.peek().is_some_and(|(i, _)| *i < pos) {
            depth += events.next().unwrap().1;
        }
    }
    Ok(out)
}

pub fn locations(text: &str) -> Result<Vec<(String, Range<usize>)>> {
    Ok(Server::read(text.into(), true)?.locations)
}

#[cfg(test)]
mod tests {
    use super::*;
    const INPUT: &str = "events {}\r\nhttp {\r\n    server {\r\n        # 商城\r\n        listen [::]:8080 ssl;\r\n        location /api { return 200 \"}\"; } # {\r\n    }\r\n}\r\n";
    #[test]
    fn disable_round_trip() {
        let doc = Document::parse(INPUT.into()).unwrap();
        let s = &doc.servers[0];
        assert_eq!(s.category, "商城");
        assert!(s.matches(1, "8080") && !s.matches(1, "80") && s.matches(2, "/API"));
        let off = doc.change(Edit::Toggle(0)).unwrap().0;
        assert!(!off.servers[0].enabled);
        assert_eq!(off.change(Edit::Toggle(0)).unwrap().0.source, INPUT);
    }
    #[test]
    fn edit_disabled_keeps_state_and_neighbors() {
        let doc =
            Document::parse("http { server { listen 80; } server {listen 81;} }".into()).unwrap();
        let off = doc.change(Edit::Toggle(0)).unwrap().0;
        let changed = off
            .change(Edit::Save {
                index: Some(0),
                text: "server { listen 90; }".into(),
                category: "测试".into(),
            })
            .unwrap()
            .0;
        assert!(!changed.servers[0].enabled);
        assert_eq!(changed.servers[0].category, "测试");
        assert_eq!(changed.servers[1].listen, ["81"]);
        assert_eq!(changed.change(Edit::Delete(0)).unwrap().0.servers.len(), 1);
    }
    #[test]
    fn category_and_nested_location_preserve_other_content() -> Result<()> {
        let original = "events {}\nhttp {\n    server {\n        # 示例\n        location / {\n            location /assets {return 200 \"{ok}\";}\n        }\n    }\n}\n";
        let doc = Document::parse(original.into())?;
        let s = &doc.servers[0];
        assert_eq!(s.locations.len(), 2);
        let (next, _) = doc.change(Edit::Save {
            index: Some(0),
            text: doc.editor_text(s),
            category: String::new(),
        })?;
        assert_eq!(next.source, original.replace("        # 示例\n", ""));
        Ok(())
    }

    #[test]
    fn invalid_edits_are_rejected() {
        let doc = Document::parse("http {}".into()).unwrap();
        for text in ["server {", "server {} server {}", "http {}"] {
            assert!(
                doc.change(Edit::Save {
                    index: None,
                    text: text.into(),
                    category: String::new()
                })
                .is_err()
            );
        }
    }
}
