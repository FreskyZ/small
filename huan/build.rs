
fn main() {
    println!("cargo:rustc-env=BUILD_TIMESTAMP={}", jiff::Timestamp::now().round(jiff::Unit::Second).unwrap());
}
