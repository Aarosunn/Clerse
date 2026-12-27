use super::chats::{chat_of, reply, said_by_you};
use super::*;

pub const TREE: &str = r#"Inserting 5 walks down from the root, going left at 8, right at 3, and left at 6.

```ui
root = Col([steps, tree])
steps = Steps("Insert 5", [Step("At 8", "done", "5 < 8, go left"), Step("At 3", "done", "5 > 3, go right"), Step("At 6", "done", "5 < 6, left child is empty"), Step("Place", "done", "5 becomes left child of 6")])
tree = Tree("BST after inserting 5", ["8", ["3", "1", ["6", "5*", null]], ["10", null, "14"]])
```

Each comparison discards one whole subtree, so the search takes one step per level, here 3 comparisons."#;

pub const ADDER: &str = r#"A full adder adds three bits, A, B and carry-in, and gives a sum bit and a carry-out.

```ui
root = Col([fa, tt])
fa = Logic("Full adder", ["X = XOR(A, B)", "S = XOR(X, Cin)", "C1 = AND(A, B)", "C2 = AND(X, Cin)", "Cout = OR(C1, C2)"])
tt = Table("Truth table", ["A", "B", "Cin", "S", "Cout"], [["0", "0", "0", "0", "0"], ["0", "1", "1", "0", "1"], ["1", "1", "0", "0", "1"], ["1", "1", "1", "1", "1"]])
```

The table shows four of the eight input rows."#;

pub const FILTER: &str = r#"The output of an RC low-pass filter falls as the frequency rises.

```ui
root = Col([circ, plot])
circ = Card("RC low-pass filter", [net])
net = Circuit("Vin to Vout", [Down([V("Vin", "1 V")]), R("R", "1 kΩ"), Tap("Vout"), Down([C("C", "159 nF")])])
plot = Plot("Gain |Vout/Vin| vs f/fc", ["1/sqrt(1+x^2)"], [0, 5], "f / f_c", "gain")
```

Below the cutoff the capacitor is nearly open."#;

const FACTS: &str = r#"The build takes 42 seconds now.

```ui
root = Col([nums, chart])
nums = Row([a, b])
a = Stat("Build time", "42 s", "was 71 s")
b = Stat("Crates", 128)
chart = Bar("Where the time goes", ["codegen", "typeck", "link"], [21, 13, 8], "s")
```

- In a list it is as wide as the item:

  ```ui
  root = Flow("How it runs", ["ui[Client] -> d[Daemon]: socket", "d -> db[SQLite]"])
  ```
"#;

const BROKEN: &str = "This one cannot be drawn, so its text stays:\n\n```ui\nroot = Canvas([circle, square)\ncircle = Shape(\"round\"\n```\n\nAnd on it goes.";

pub(super) fn canvas_figures() -> Scene {
    let ask = |text, answer| [said_by_you(text), reply(answer)];
    let items = [
        ask("Insert 5 into the tree", TREE),
        ask("How does a full adder work?", ADDER),
        ask("What does an RC low-pass do?", FILTER),
    ];
    chat_of(items.into_iter().flatten().collect(), false)
}

pub(super) fn canvas_figures_more() -> Scene {
    let ask = |text, answer| [said_by_you(text), reply(answer)];
    let items = [
        ask("Where does the build time go?", FACTS),
        ask("Draw me a circle", BROKEN),
    ];
    chat_of(items.into_iter().flatten().collect(), false)
}
