//! Dev harness: `treat in.f32 out.f32 width height 'json params'` (RGBA f32, no band split).
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (w, h): (usize, usize) = (a[3].parse().unwrap(), a[4].parse().unwrap());
    let bytes = std::fs::read(&a[1]).unwrap();
    let mut px: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let json = format!("{{{}\"_image\":{{\"x\":0,\"y\":0,\"canvasWidth\":{w},\"canvasHeight\":{h}}}}}", a[5]);
    let t = std::time::Instant::now();
    let code = skin_tone_lab::process(&mut px, w, h, 4, true, 8, &json);
    eprintln!("code {code} in {:?}", t.elapsed());
    std::fs::write(&a[2], px.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
}
