fn main() {
    let mut total: i64 = 0;
    for i in 0..50_000_000i64 {
        total += (i * 7 + 3) % 1000;
    }
    println!("{}", total);
}
