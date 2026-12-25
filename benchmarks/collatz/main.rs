fn main() {
    let mut best: i64 = 0;
    let mut best_steps: i64 = 0;
    for n in 1..1_500_000i64 {
        let mut x = n;
        let mut steps: i64 = 0;
        while x != 1 {
            if x % 2 == 0 {
                x /= 2;
            } else {
                x = 3 * x + 1;
            }
            steps += 1;
        }
        if steps > best_steps {
            best_steps = steps;
            best = n;
        }
    }
    println!("{}", best);
}
