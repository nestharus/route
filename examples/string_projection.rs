use artifact_route::{json, value};
use std::io::{self, Read};
fn main() {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input).unwrap();
    let value = value::from_str(&input).unwrap();
    let mut strings = value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_pystr().unwrap().clone())
        .collect::<Vec<_>>();
    strings.sort();
    println!("{}", json!(strings).pretty(true));
}
