// SPDX-License-Identifier: MIT
// Build with baseline x86-64, NOT the optimized target. Check before launching
// the optional x86-64-v3 build. AVX feature detection includes OS support.
fn main() {
    let required = [
        ("sse3", std::is_x86_feature_detected!("sse3")),
        ("ssse3", std::is_x86_feature_detected!("ssse3")),
        ("sse4.1", std::is_x86_feature_detected!("sse4.1")),
        ("sse4.2", std::is_x86_feature_detected!("sse4.2")),
        ("popcnt", std::is_x86_feature_detected!("popcnt")),
        ("cmpxchg16b", std::is_x86_feature_detected!("cmpxchg16b")),
        ("avx", std::is_x86_feature_detected!("avx")),
        ("avx2", std::is_x86_feature_detected!("avx2")),
        ("bmi1", std::is_x86_feature_detected!("bmi1")),
        ("bmi2", std::is_x86_feature_detected!("bmi2")),
        ("f16c", std::is_x86_feature_detected!("f16c")),
        ("fma", std::is_x86_feature_detected!("fma")),
        ("lzcnt", std::is_x86_feature_detected!("lzcnt")),
        ("movbe", std::is_x86_feature_detected!("movbe")),
        ("xsave", std::is_x86_feature_detected!("xsave")),
    ];
    let mut missing: Vec<&str> = required.iter().filter_map(|&(name, ok)| (!ok).then_some(name)).collect();
    // LAHF/SAHF in long mode is CPUID extended leaf 80000001h ECX bit 0.
    use std::arch::x86_64::__cpuid;
    let lahf = unsafe { __cpuid(0x8000_0000).eax >= 0x8000_0001 && __cpuid(0x8000_0001).ecx & 1 != 0 };
    if !lahf { missing.push("lahf-sahf"); }
    if missing.is_empty() {
        println!("x86-64-v3 feature check: OK");
    } else {
        eprintln!("x86-64-v3 unavailable: {}. Use generic fm1-live.exe instead.", missing.join(", "));
        std::process::exit(2);
    }
}
