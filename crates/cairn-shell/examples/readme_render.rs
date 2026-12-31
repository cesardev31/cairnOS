//! Reproducible documentation renders, with example data and explicit language.
use cairn_shell::{paint::Canvas, desktop_render::TextPainter};
use std::path::Path;
fn save(path: &Path, c: &Canvas) {
    let mut e=png::Encoder::new(std::fs::File::create(path).unwrap(),c.width as u32,c.height as u32);
    e.set_color(png::ColorType::Rgb);e.set_depth(png::BitDepth::Eight);
    let ppm=c.to_ppm();let pixels=ppm.splitn(4,|b|*b==b'\n').nth(3).unwrap();
    e.write_header().unwrap().write_image_data(pixels).unwrap();
}
fn main() {
    let args:Vec<_>=std::env::args().collect();
    if args.get(1).map(String::as_str)==Some("--ppm") {
        let data=std::fs::read(&args[2]).unwrap();let parts:Vec<_>=data.splitn(4,|b|*b==b'\n').collect();
        assert_eq!(parts[0],b"P6");let dims:Vec<usize>=std::str::from_utf8(parts[1]).unwrap().split_whitespace().map(|s|s.parse().unwrap()).collect();
        let mut c=Canvas::new(dims[0],dims[1]);
        for (p,b) in c.data.iter_mut().zip(parts[3].chunks_exact(3)){*p=[b[2] as f32/255.,b[1] as f32/255.,b[0] as f32/255.,1.];}
        save(Path::new(&args[3]),&c);return;
    }
    let language=args.get(1).map(String::as_str).unwrap_or("en");
    cairn_shell::i18n::set(language);
    let dir=Path::new(&args[2]);std::fs::create_dir_all(dir).unwrap();
    let mut text=cairn_shell::text::FontText::new().unwrap();
    let mut desktop=cairn_shell::scene::DesktopShell::new(1366.,768.,true);
    desktop.tick(1000);
    let _ = cairn_shell::preferences::cached();
    cairn_shell::i18n::set(language);
    let canvas=cairn_shell::desktop_render::render_desktop(&desktop,("10:24","Tue, 22 Dec"),&mut text);
    save(&dir.join("desktop.png"),&canvas);
    let store_dir=std::env::temp_dir().join(format!("cairn-readme-notes-{}",std::process::id()));
    let mut store=cairn_shell::notes_store::Store::load(store_dir.clone());
    let i=store.create("");store.edit(i,"Ideas for CairnOS\nA desktop of my own.\n\n- [ ] Try the live image\n- [x] Explore the terminal tabs\n- [ ] Choose a wallpaper".into());
    let mut notes=cairn_shell::notes::Notes::new(store);
    save(&dir.join("notes.png"),&notes.paint(1080,680,&mut text));
    let _=std::fs::remove_dir_all(store_dir);
    let mut monitor=cairn_shell::monitor::View::new(1000);
    monitor.page=cairn_shell::monitor::Page::Performance;
    save(&dir.join("monitor.png"),&monitor.paint(1060,660,&mut text));
    let style=cairn_shell::desktop_render::TextStyle{size_px:16.,weight:450.,display:false,color:cairn_shell::paint::Color::WHITE};
    let mut terminal=Canvas::new(900,270);
    terminal.data.fill([0.10,0.06,0.06,1.]);
    let frame=cairn_shell::decoration::FrameStyle{title:"Terminal".into(),active:true,lights_hover:false,terminal_tabs:true,bare:false,maximized:false,fill:cairn_shell::decoration::Fill::Glass,tabs:vec!["~/Projects/cairnOS".into(),"~/Documents".into(),"~/Downloads".into()],tab:2};
    let header=cairn_shell::decoration::draw_header(900,&frame,&desktop.theme,&mut text);
    terminal.draw_canvas(&header,0,0);text.draw(&mut terminal,30.,130.,"cairn@cairn:~/Projects/cairnOS $",style);
    save(&dir.join("terminal.png"),&terminal);
}
