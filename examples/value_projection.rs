//! Qualification of pre-transport routing values; not an operating frontend.
fn main() {
    let index = std::env::args().nth(1).expect("index");
    let value = artifact_route::route("image", None, &index, false).unwrap();
    println!("{}", value.pretty(true));
}
