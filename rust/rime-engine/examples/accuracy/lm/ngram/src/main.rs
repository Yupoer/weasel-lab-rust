//! Counts 2..=6 character n-grams in a file of CJK runs (one run per line).
//! usage: ngram <runs.txt> <out.tsv> <min-count>
//! N-grams are split into hash buckets so each thread counts one bucket at a time.
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::io::{BufWriter, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::{env, fs, thread};

const BUCKETS: usize = 32;

fn main() {
    let args: Vec<String> = env::args().collect();
    let text = fs::read_to_string(&args[1]).expect("read runs");
    let min: u32 = args[3].parse().expect("min count");
    let runs: Vec<(&str, Vec<usize>)> = text
        .lines()
        .map(|r| (r, r.char_indices().map(|(i, _)| i).chain([r.len()]).collect()))
        .collect();
    let hasher = RandomState::new();
    let next = AtomicUsize::new(0);
    let out = Mutex::new(BufWriter::new(fs::File::create(&args[2]).expect("create output")));
    thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| loop {
                let bucket = next.fetch_add(1, Ordering::Relaxed);
                if bucket >= BUCKETS {
                    break;
                }
                let mut counts: HashMap<&str, u32> = HashMap::new();
                for (run, bounds) in &runs {
                    let chars = bounds.len() - 1;
                    for n in 2..=6.min(chars) {
                        for i in 0..=chars - n {
                            let gram = &run[bounds[i]..bounds[i + n]];
                            if hasher.hash_one(gram) as usize % BUCKETS == bucket {
                                *counts.entry(gram).or_insert(0) += 1;
                            }
                        }
                    }
                }
                let mut w = out.lock().unwrap();
                for (gram, c) in counts {
                    if c >= min {
                        writeln!(w, "{gram}\t{c}").unwrap();
                    }
                }
            });
        }
    });
}
