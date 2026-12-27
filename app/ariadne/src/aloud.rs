//! 正看着的内容，讲给屏幕阅读器听。
//!
//! 界面上的按钮、菜单由 Slint 自己讲；内容是画出来的，屏幕阅读器看不见，由这里另给一棵树，
//! 接在界面里 `accessible-id: "content"` 的那一块下面（third_party/i-slint-backend-winit）。
//! 没有谁在读的时候，什么都不做。

pub mod page;
pub mod who;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use accesskit::{ActionRequest, Node, NodeId, TreeInfo, TreeUpdate};
use i_slint_backend_winit::content::{self, Content, TREE};
use slint::Window;
use specular_anim::Waker;

/// 一起写好、一起换掉的一批节点；`stamp` 变了才算换过。
#[derive(Clone)]
pub struct Batch {
    pub key: u64,
    pub stamp: u64,
    pub nodes: Rc<Vec<(NodeId, Node)>>,
}

/// 此刻的整棵树。
pub struct Scene {
    pub root: NodeId,
    pub focus: NodeId,
    /// 多的、不常变的，按批比较。
    pub batches: Vec<Batch>,
    /// 常变的几个，一个个比较。
    pub own: Vec<(NodeId, Node)>,
}

impl Scene {
    /// 和 `old` 比有什么不同；都一样是 `None`。`old` 是 `None` 时全都给。
    fn since(&self, old: Option<&Scene>) -> Option<TreeUpdate> {
        let had: HashMap<u64, u64> = old
            .iter()
            .flat_map(|o| o.batches.iter().map(|b| (b.key, b.stamp)))
            .collect();
        let was: HashMap<NodeId, &Node> = old
            .iter()
            .flat_map(|o| o.own.iter().map(|(i, n)| (*i, n)))
            .collect();
        let mut nodes = Vec::new();
        for b in &self.batches {
            if had.get(&b.key) != Some(&b.stamp) {
                nodes.extend(b.nodes.iter().cloned());
            }
        }
        for (i, n) in &self.own {
            if was.get(i) != Some(&n) {
                nodes.push((*i, n.clone()));
            }
        }
        let moved = old.is_none_or(|o| o.root != self.root);
        if nodes.is_empty() && !moved && old.is_some_and(|o| o.focus == self.focus) {
            return None;
        }
        // 根变了也要说一遍它是根：accesskit_consumer 0.39 换掉根的时候会忘了它挂在窗口的
        // 哪儿，只有说了才重新挂上。
        let root = moved || nodes.iter().any(|(i, _)| *i == self.root);
        Some(TreeUpdate {
            nodes,
            tree: root.then(|| TreeInfo::new(self.root)),
            tree_id: TREE,
            focus: self.focus,
        })
    }
}

/// 窗口那边随时会来要整棵树，这时 `App` 也许正借出去，所以单放着。
pub struct Aloud {
    scene: RefCell<Option<Scene>>,
    /// 屏幕阅读器要做的事，等 `App` 来取。
    asks: RefCell<Vec<ActionRequest>>,
    /// 有谁来要过，手边还没有。
    wanted: Cell<bool>,
    wake: Waker,
}

impl Aloud {
    pub fn new(wake: Waker) -> Rc<Aloud> {
        let a = Rc::new(Aloud {
            scene: RefCell::default(),
            asks: RefCell::default(),
            wanted: Cell::new(false),
            wake,
        });
        content::install(Rc::clone(&a) as Rc<dyn Content>);
        a
    }

    /// 有没有谁在读。
    pub fn wanted(&self, window: &Window) -> bool {
        self.wanted.get() || content::is_read(window)
    }

    /// 换成此刻的样子，只送变了的。
    pub fn show(&self, window: &Window, scene: Option<Scene>) {
        self.wanted.set(false);
        let mut now = self.scene.borrow_mut();
        let fresh = now.is_none() != scene.is_none();
        let change = scene.as_ref().and_then(|s| s.since(now.as_ref()));
        *now = scene;
        // 送出去时会回过头来要整棵树。
        drop(now);
        if fresh {
            content::reload(window);
        } else if let Some(u) = change {
            content::update(window, u);
        }
    }

    /// 没有谁在读了：手边的不留着，再有谁来，从头写。
    pub fn forget(&self) {
        let had = self.scene.borrow_mut().take();
        drop(had);
    }

    pub fn take(&self) -> Vec<ActionRequest> {
        std::mem::take(&mut self.asks.borrow_mut())
    }
}

impl Content for Aloud {
    fn whole(&self) -> Option<TreeUpdate> {
        let scene = self.scene.borrow();
        if scene.is_none() {
            self.wanted.set(true);
            (self.wake)();
        }
        scene.as_ref()?.since(None)
    }

    fn act(&self, request: ActionRequest) {
        self.asks.borrow_mut().push(request);
        (self.wake)();
    }
}

#[cfg(test)]
mod tests {
    use accesskit::Role;

    use super::*;

    fn scene(root: u64, focus: u64, stamp: u64, name: &str) -> Scene {
        let mut n = Node::new(Role::Document);
        n.set_label(name);
        let kid = Node::new(Role::Label);
        Scene {
            root: NodeId(root),
            focus: NodeId(focus),
            batches: vec![Batch {
                key: 1,
                stamp,
                nodes: Rc::new(vec![(NodeId(9), kid)]),
            }],
            own: vec![(NodeId(root), n)],
        }
    }

    #[test]
    fn only_what_changed_is_sent() {
        let a = scene(1, 1, 1, "甲");
        let all = a.since(None).unwrap();
        assert_eq!(all.nodes.len(), 2);
        assert!(all.tree.is_some());
        assert!(scene(1, 1, 1, "甲").since(Some(&a)).is_none());

        let ids = |s: Scene| {
            let u = s.since(Some(&a)).unwrap();
            let ids: Vec<u64> = u.nodes.iter().map(|(i, _)| i.0).collect();
            (ids, u.tree.is_some())
        };
        assert_eq!(ids(scene(1, 1, 1, "乙")), (vec![1], true));
        assert_eq!(ids(scene(1, 1, 2, "甲")), (vec![9], false));
        assert_eq!(ids(scene(1, 9, 1, "甲")), (vec![], false));
        assert_eq!(ids(scene(2, 2, 1, "甲")), (vec![2], true));
    }
}
