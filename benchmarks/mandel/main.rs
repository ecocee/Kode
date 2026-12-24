fn main() {
    let mut count: i64 = 0;
    for py in 0..300 {
        for px in 0..300 {
            let x0 = f64::from(px) / 300.0 * 3.5 - 2.5;
            let y0 = f64::from(py) / 300.0 * 2.0 - 1.0;
            let mut x = 0.0f64;
            let mut y = 0.0f64;
            let mut i: i64 = 0;
            while x * x + y * y <= 4.0 && i < 300 {
                let xt = x * x - y * y + x0;
                y = 2.0 * x * y + y0;
                x = xt;
                i += 1;
            }
            count += i;
        }
    }
    println!("{}", count);
}
