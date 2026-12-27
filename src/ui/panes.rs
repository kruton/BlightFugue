use crate::session::CONSOLE;
use ratatui::layout::Rect;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_layout_and_focus() {
        let mut layout = Layout::default();
        let area = Rect::new(0, 0, 81, 21);
        layout.split(CONSOLE, "b", true, area).unwrap();
        layout.split("b", "c", false, area).unwrap();
        let (views, bars) = layout.geometry(area, "c");
        assert_eq!(views[2].area, Rect::new(41, 11, 40, 10));
        assert_eq!(layout.neighbor("c", "left", area).unwrap(), CONSOLE);
        assert_eq!(layout.neighbor("b", "down", area).unwrap(), "c");
        assert_eq!(bars.len(), 2);
        assert_eq!(layout.geometry(Rect::new(0, 0, 30, 9), "c").0.len(), 1);
        assert!(layout
            .split("c", "d", true, Rect::new(0, 0, 50, 12))
            .is_err());
        layout.replace("c", "b");
        assert_eq!(layout.geometry(area, "b").0, views);
        layout.drag = Some(bars[1].clone());
        layout.move_divider(70, 0);
        assert_eq!(layout.geometry(area, "c").0[1].area.height, 5);
        layout.resize("c", 40);
        assert_eq!(layout.geometry(area, "c").0[2].area.height, 8);
        layout.balance();
        layout.replace("c", "d");
        assert_eq!(layout.geometry(area, "d").0[2].id, views[2].id);
        assert_eq!(layout.remove("d").unwrap(), "b");
        assert_eq!(layout.geometry(area, "b").0.len(), 2);
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Node {
    Leaf(u64, String),
    Pair {
        vertical: bool,
        percent: u16,
        children: Box<[Node; 2]>,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub id: u64,
    pub name: String,
    pub has_prompt: bool,
    pub area: Rect,
}
impl View {
    pub fn output(&self, multi: bool) -> Rect {
        let mut area = self.area;
        area.y += u16::from(multi);
        area.height = area
            .height
            .saturating_sub(u16::from(self.has_prompt) + u16::from(multi));
        area
    }
    pub fn label(&self) -> &str {
        if self.name == CONSOLE {
            "console"
        } else {
            &self.name
        }
    }
}
#[derive(Clone, Debug)]
pub struct Divider {
    pub area: Rect,
    pub parent: Rect,
    pub path: Vec<usize>,
    pub vertical: bool,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Layout {
    root: Node,
    next: u64,
    #[serde(skip)]
    pub area: Rect,
    #[serde(skip)]
    pub views: Vec<View>,
    #[serde(skip)]
    pub drag: Option<Divider>,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            root: Node::Leaf(1, CONSOLE.into()),
            next: 2,
            area: Rect::default(),
            views: vec![],
            drag: None,
        }
    }
}
impl Node {
    fn contains(&self, name: &str) -> bool {
        match self {
            Self::Leaf(_, n) => n == name,
            Self::Pair { children, .. } => children.iter().any(|c| c.contains(name)),
        }
    }
    fn first(&self) -> &str {
        match self {
            Self::Leaf(_, n) => n,
            Self::Pair { children, .. } => children[0].first(),
        }
    }
    fn leaf(&mut self, name: &str) -> Option<&mut Self> {
        match self {
            Self::Pair { children, .. } => children.iter_mut().find_map(|c| c.leaf(name)),
            _ if self.contains(name) => Some(self),
            _ => None,
        }
    }
    fn min(&self) -> (u16, u16) {
        match self {
            Self::Leaf(..) => (20, 5),
            Self::Pair {
                vertical, children, ..
            } => {
                let (w, h) = children[0].min();
                let (x, y) = children[1].min();
                if *vertical {
                    (w.saturating_add(x).saturating_add(1), h.max(y))
                } else {
                    (w.max(x), h.saturating_add(y).saturating_add(1))
                }
            }
        }
    }
    fn visit(
        &self,
        area: Rect,
        path: &mut Vec<usize>,
        views: &mut Vec<View>,
        bars: &mut Vec<Divider>,
    ) {
        match self {
            Self::Leaf(id, name) => views.push(View {
                id: *id,
                name: name.clone(),
                has_prompt: false,
                area,
            }),
            Self::Pair {
                vertical,
                percent,
                children,
            } => {
                let v = *vertical;
                let len = if v { area.width } else { area.height } - 1;
                let min = |n: &Node| if v { n.min().0 } else { n.min().1 };
                let cut = ((len as u32 * *percent as u32 / 100) as u16)
                    .clamp(min(&children[0]), len - min(&children[1]));
                let rect = |pos, size| {
                    if v {
                        Rect::new(area.x + pos, area.y, size, area.height)
                    } else {
                        Rect::new(area.x, area.y + pos, area.width, size)
                    }
                };
                bars.push(Divider {
                    area: rect(cut, 1),
                    parent: area,
                    path: path.clone(),
                    vertical: v,
                });
                for (i, r) in [rect(0, cut), rect(cut + 1, len - cut)]
                    .into_iter()
                    .enumerate()
                {
                    path.push(i);
                    children[i].visit(r, path, views, bars);
                    path.pop();
                }
            }
        }
    }
    fn remove(&mut self, name: &str) -> Option<String> {
        if let Self::Pair { children, .. } = self {
            for i in 0..2 {
                if matches!(&children[i], Self::Leaf(_, n) if n == name) {
                    *self = children[1 - i].clone();
                    return Some(self.first().into());
                }
                if let Some(n) = children[i].remove(name) {
                    return Some(n);
                }
            }
        }
        None
    }
    fn resize(&mut self, name: &str, p: u16) {
        if let Self::Pair {
            children, percent, ..
        } = self
        {
            for (i, c) in children.iter_mut().enumerate() {
                if matches!(c, Self::Leaf(_, n) if n == name) {
                    *percent = if i == 0 { p } else { 100 - p };
                    return;
                }
                c.resize(name, p);
            }
        }
    }
    fn balance(&mut self) {
        if let Self::Pair {
            children, percent, ..
        } = self
        {
            *percent = 50;
            for c in children.iter_mut() {
                c.balance()
            }
        }
    }
}
impl Layout {
    pub fn valid(&self, names: &std::collections::HashSet<String>, active: &str) -> bool {
        fn visit(node: &Node, names: &mut std::collections::HashSet<String>, next: u64) -> bool {
            match node {
                Node::Leaf(id, name) => *id < next && names.remove(name),
                Node::Pair {
                    percent, children, ..
                } => (1..100).contains(percent) && children.iter().all(|c| visit(c, names, next)),
            }
        }
        self.next < u64::MAX
            && self.root.contains(active)
            && visit(&self.root, &mut names.clone(), self.next)
    }

    pub fn geometry(&self, area: Rect, active: &str) -> (Vec<View>, Vec<Divider>) {
        let (mut views, mut bars) = (vec![], vec![]);
        let (w, h) = self.root.min();
        if area.width < w || area.height < h {
            let mut tree = self.root.clone();
            if let Some(Node::Leaf(id, _)) = tree.leaf(active) {
                views.push(View {
                    id: *id,
                    name: active.into(),
                    has_prompt: false,
                    area,
                })
            }
        } else {
            self.root.visit(area, &mut vec![], &mut views, &mut bars)
        }
        (views, bars)
    }
    pub fn replace(&mut self, old: &str, new: &str) {
        self.drag = None;
        if !self.root.contains(new) {
            if let Some(Node::Leaf(_, n)) = self.root.leaf(old) {
                *n = new.into()
            } else {
                self.root = Node::Leaf(self.next, new.into());
                self.next += 1;
            }
        }
    }
    pub fn split(&mut self, old: &str, new: &str, v: bool, area: Rect) -> Result<(), &'static str> {
        if self.root.contains(new) {
            return Ok(());
        }
        let mut root = self.root.clone();
        let leaf = root.leaf(old).ok_or("No focused pane")?;
        *leaf = Node::Pair {
            vertical: v,
            percent: 50,
            children: Box::new([leaf.clone(), Node::Leaf(self.next, new.into())]),
        };
        let (w, h) = root.min();
        if w > area.width || h > area.height {
            return Err("Not enough space for another pane");
        }
        self.next += 1;
        self.root = root;
        Ok(())
    }
    pub fn only(&mut self, name: &str) {
        if let Some(n) = self.root.leaf(name) {
            self.root = n.clone()
        }
    }
    pub fn remove(&mut self, name: &str) -> Option<String> {
        self.drag = None;
        self.root.remove(name)
    }
    pub fn resize(&mut self, name: &str, p: u16) {
        self.root.resize(name, p)
    }
    pub fn balance(&mut self) {
        self.root.balance()
    }
    pub fn move_divider(&mut self, x: u16, y: u16) {
        let Some(d) = &self.drag else { return };
        let mut n = &mut self.root;
        for &i in &d.path {
            if let Node::Pair { children, .. } = n {
                n = &mut children[i]
            } else {
                return;
            }
        }
        if let Node::Pair { percent, .. } = n {
            let (p, len) = if d.vertical {
                (x.saturating_sub(d.parent.x), d.parent.width)
            } else {
                (y.saturating_sub(d.parent.y), d.parent.height)
            };
            *percent =
                ((p as u32 * 100 + (len as u32 - 1) / 2) / (len as u32 - 1)).clamp(1, 99) as u16;
        }
    }
    pub fn neighbor(&self, name: &str, dir: &str, area: Rect) -> Option<String> {
        let (v, _) = self.geometry(area, name);
        let i = v.iter().position(|p| p.name == name)?;
        let a = v[i].area;
        let dest = match dir {
            "next" => v.get((i + 1) % v.len()),
            "prev" => v.get((i + v.len() - 1) % v.len()),
            _ => v
                .iter()
                .filter(|p| {
                    let b = p.area;
                    let across = a.y < b.bottom() && b.y < a.bottom();
                    let stacked = a.x < b.right() && b.x < a.right();
                    match dir {
                        "left" => across && b.right().checked_add(1) == Some(a.x),
                        "right" => across && a.right().checked_add(1) == Some(b.x),
                        "up" => stacked && b.bottom().checked_add(1) == Some(a.y),
                        "down" => stacked && a.bottom().checked_add(1) == Some(b.y),
                        _ => false,
                    }
                })
                .max_by_key(|p| {
                    let b = p.area;
                    if matches!(dir, "left" | "right") {
                        a.bottom().min(b.bottom()).saturating_sub(a.y.max(b.y))
                    } else {
                        a.right().min(b.right()).saturating_sub(a.x.max(b.x))
                    }
                }),
        };
        dest.map(|p| p.name.clone())
    }
}
