fn main() {
    let n: usize = 10_000_000;
    let mut f = vec![1u8; n + 1];
    f[0] = 0;
    f[1] = 0;
    let mut i = 2usize;
    while i * i <= n {
        if f[i] != 0 {
            let mut j = i * i;
            while j <= n {
                f[j] = 0;
                j += i;
            }
        }
        i += 1;
    }
    let mut count: i64 = 0;
    for k in 0..=n {
        if f[k] != 0 {
            count += 1;
        }
    }
    println!("{}", count);
}
