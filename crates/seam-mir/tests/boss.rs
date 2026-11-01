//! Golden tests of the back end on the hand-built Boss example.

use seam_mir::cost::chain_cost;
use seam_mir::emit::emit;
use seam_mir::examples;
use seam_mir::mir::FnId;

#[test]
fn boss_example_data_pack() {
    let pack = emit(&examples::boss());
    insta::assert_snapshot!(pack.dump());
}

#[test]
fn boss_example_chain_costs() {
    let program = examples::boss();
    let lines: Vec<String> = (0..program.functions.len())
        .map(|index| {
            let id = FnId(index);
            let cost = chain_cost(&program, id).expect("the example does not recurse");
            format!("{} = {cost}", program.resource(id))
        })
        .collect();
    insta::assert_snapshot!(lines.join("\n"));
}
