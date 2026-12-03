//! Editor "Sincronizar letra": a pessoa cola a letra, marca cada linha no ritmo da música
//! (Espaço) e salva. A letra fica guardada no computador e, se quiser, é publicada no LRCLIB.

use crate::app::App;
use crate::lyrics::{self, Lyrics};
use crate::media::{Command, LyricsState, Track};
use crate::widgets as w;
use eframe::egui::{self, Align, Color32, Layout, RichText, vec2};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Paste,
    Tap,
    Review,
    Done,
}

#[derive(Clone, Default)]
enum Publish {
    #[default]
    Off,
    Working,
    Done,
    Failed(String),
}

pub struct Editor {
    pub open: bool,
    track: Option<Track>,
    step: Step,
    text: String,
    lines: Vec<String>,
    /// Momento (na música) em que cada linha começa; só as já marcadas.
    times: Vec<f32>,
    offset: f32,
    publish: bool,
    status: Arc<Mutex<Publish>>,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            open: false,
            track: None,
            step: Step::Paste,
            text: String::new(),
            lines: Vec::new(),
            times: Vec::new(),
            offset: 0.0,
            publish: true,
            status: Arc::default(),
        }
    }
}

impl Editor {
    /// Abre o editor para a música tocando, já com a letra (sem tempos) se houver uma.
    pub fn start(&mut self, track: Track, prefill: String, publish: bool) {
        *self = Self { open: true, track: Some(track), text: prefill, publish, ..Self::default() };
    }
}

/// Abre o editor para a música tocando agora (chamado pelo painel e pelas Preferências).
pub fn open_for_current(app: &mut App) {
    let Some(media) = &app.media else { return };
    let (pb, lyrics) = media.snapshot();
    let Some(pb) = pb else { return };
    let prefill = match lyrics {
        LyricsState::Found(l) => l.plain_text(),
        _ => String::new(),
    };
    app.sync.start(pb.track, prefill, app.settings.publish_lyrics);
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let builder = egui::ViewportBuilder::default()
        .with_title("Sincronizar letra")
        .with_inner_size([520.0, 600.0])
        .with_min_inner_size([420.0, 460.0])
        .with_always_on_top();
    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("sync"), builder, |ui, _| {
        if ui.ctx().input(|i| i.viewport().close_requested()) {
            app.sync.open = false;
        }
        let fill = ui.visuals().panel_fill;
        egui::Frame::new().fill(fill).inner_margin(18.0).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            content(app, ui);
        });
    });
}

fn content(app: &mut App, ui: &mut egui::Ui) {
    let Some(track) = app.sync.track.clone() else { return };
    let accent = crate::prefs::accent(&app.theme);
    let weak = ui.visuals().weak_text_color();

    ui.label(RichText::new(&track.title).size(18.0).strong());
    ui.label(RichText::new(&track.artist).color(weak));
    ui.add_space(10.0);

    // Posição atual da música (só se ainda for a mesma).
    let now = Instant::now();
    let playback = app.media.as_ref().and_then(|m| m.snapshot().0);
    let same = playback.as_ref().is_some_and(|p| p.track.title == track.title && p.track.artist == track.artist);
    let pos = playback.as_ref().filter(|_| same).map(|p| p.position_now(now));
    let playing = playback.as_ref().is_some_and(|p| p.playing);
    if pos.is_some() && playing {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
    }

    match app.sync.step {
        Step::Paste => paste(app, ui, &track, accent),
        Step::Tap => tap(app, ui, pos, accent),
        Step::Review => review(app, ui, &track, pos, accent),
        Step::Done => done(app, ui, accent),
    }
}

fn paste(app: &mut App, ui: &mut egui::Ui, track: &Track, accent: Color32) {
    let ed = &mut app.sync;
    ui.label("1. Cole a letra, um verso por linha.");
    ui.horizontal(|ui| {
        if ui.button("Ver no Letras").clicked() {
            crate::update::open(&lyrics::letras_search_url(track));
        }
        ui.label(RichText::new("abre a busca no navegador para você copiar").size(11.5).color(ui.visuals().weak_text_color()));
    });
    ui.add_space(6.0);
    let bottom = 44.0;
    egui::ScrollArea::vertical().max_height(ui.available_height() - bottom).show(ui, |ui| {
        ui.add_sized(
            [ui.available_width(), (ui.available_height() - 4.0).max(200.0)],
            egui::TextEdit::multiline(&mut ed.text).hint_text("Cole a letra aqui…").font(egui::TextStyle::Body),
        );
    });
    ui.add_space(8.0);
    let lines: Vec<String> = ed.text.lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect();
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{} linhas", lines.len())).color(ui.visuals().weak_text_color()));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let go = egui::Button::new(RichText::new("Começar a marcar").color(w::contrast_on(accent))).fill(accent);
            if ui.add_enabled(!lines.is_empty(), go).clicked() {
                ed.lines = lines;
                ed.times.clear();
                ed.step = Step::Tap;
            }
        });
    });
}

fn tap(app: &mut App, ui: &mut egui::Ui, pos: Option<f32>, accent: Color32) {
    let weak = ui.visuals().weak_text_color();
    let text = ui.visuals().strong_text_color();
    let Some(pos) = pos else {
        ui.add_space(20.0);
        ui.label(RichText::new("Toque a música no seu player para marcar as linhas.").size(15.0));
        ui.label(RichText::new("O Halo precisa da música tocando para saber o tempo de cada linha.").color(weak));
        return;
    };
    let ed = &mut app.sync;
    ui.label("2. Aperte Espaço (ou o botão) quando cada linha começar a ser cantada.");
    ui.label(RichText::new("Começar do início da música dá o melhor resultado. Backspace desfaz a última.").size(11.5).color(weak));
    ui.add_space(12.0);

    // Atalhos: Espaço marca, Backspace desfaz.
    let (mark, undo) = ui.ctx().input(|i| (i.key_pressed(egui::Key::Space), i.key_pressed(egui::Key::Backspace)));

    let i = ed.times.len();
    let n = ed.lines.len();
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("Linha {} de {}", (i + 1).min(n), n)).color(weak));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(mmss(pos)).monospace().color(weak));
        });
    });
    ui.add_space(6.0);
    let frame = egui::Frame::new().fill(ui.visuals().extreme_bg_color).corner_radius(12).inner_margin(16.0);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(170.0);
        if let Some(prev) = i.checked_sub(1).and_then(|k| ed.lines.get(k)) {
            ui.label(RichText::new(prev).size(13.0).color(weak));
        }
        ui.add_space(6.0);
        if let Some(cur) = ed.lines.get(i) {
            ui.label(RichText::new(cur).size(22.0).strong().color(text));
        }
        ui.add_space(6.0);
        for next in ed.lines.iter().skip(i + 1).take(2) {
            ui.label(RichText::new(next).size(13.0).color(weak));
        }
    });
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        let big = egui::Button::new(RichText::new("Marcar linha  (Espaço)").size(16.0).color(w::contrast_on(accent)))
            .fill(accent)
            .min_size(vec2(220.0, 44.0));
        if ui.add(big).clicked() || mark {
            ed.times.push(pos);
        }
        if ui.add_enabled(i > 0, egui::Button::new("Desfazer").min_size(vec2(0.0, 44.0))).clicked() || (undo && i > 0) {
            ed.times.pop();
        }
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui.button("Recomeçar a música").on_hover_text("Volta a música para o início (se o player permitir)").clicked() {
            if let Some(m) = &app.media {
                m.send(Command::Previous);
            }
            app.sync.times.clear();
        }
        if ui.button("Editar a letra").clicked() {
            app.sync.step = Step::Paste;
        }
    });
    let ed = &mut app.sync;
    if ed.times.len() >= ed.lines.len() {
        ed.step = Step::Review;
    }
}

fn review(app: &mut App, ui: &mut egui::Ui, track: &Track, pos: Option<f32>, accent: Color32) {
    let weak = ui.visuals().weak_text_color();
    let text = ui.visuals().strong_text_color();
    let ed = &mut app.sync;
    ui.label("3. Confira: a linha atual acende junto com a música.");
    ui.horizontal(|ui| {
        ui.label("Adiantar / atrasar tudo");
        ui.add(egui::Slider::new(&mut ed.offset, -2.0..=2.0).step_by(0.05).show_value(false));
        ui.label(format!("{:+.2} s", ed.offset));
    });
    ui.add_space(6.0);
    let lines = final_lines(ed);
    let current = pos.and_then(|p| lines.partition_point(|(t, _)| *t <= p).checked_sub(1));
    egui::ScrollArea::vertical().max_height(ui.available_height() - 110.0).auto_shrink([false, false]).show(ui, |ui| {
        for (k, (t, l)) in lines.iter().enumerate() {
            let on = current == Some(k);
            // Tempo à esquerda e o verso numa coluna própria, que quebra linha se for comprido.
            ui.horizontal_top(|ui| {
                ui.add_sized([52.0, 18.0], egui::Label::new(RichText::new(mmss(*t)).monospace().size(11.0).color(weak)));
                ui.vertical(|ui| {
                    let line = RichText::new(l).size(if on { 15.0 } else { 13.0 }).color(if on { accent } else { text });
                    let r = ui.add(egui::Label::new(line).wrap());
                    if on && pos.is_some() {
                        r.scroll_to_me(Some(Align::Center));
                    }
                });
            });
        }
    });
    ui.add_space(8.0);
    let can_publish = track.duration.is_some();
    ui.horizontal(|ui| {
        ui.add_enabled_ui(can_publish, |ui| w::switch(ui, &mut ed.publish, accent));
        ui.label("Publicar no LRCLIB");
    });
    let note = if can_publish {
        "Fica disponível para todo mundo (e para você em outros computadores). Só envia a letra e o nome da música."
    } else {
        "Seu player não informou a duração da música, que o LRCLIB exige. A letra fica só no seu computador."
    };
    ui.label(RichText::new(note).size(11.5).color(weak));
    ui.add_space(8.0);
    let (mut redo, mut save) = (false, false);
    ui.horizontal(|ui| {
        redo = ui.button("Refazer as marcações").clicked();
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let button = egui::Button::new(RichText::new("Salvar").color(w::contrast_on(accent))).fill(accent).min_size(vec2(110.0, 30.0));
            save = ui.add(button).clicked();
        });
    });
    if redo {
        ed.times.clear();
        ed.step = Step::Tap;
    } else if save {
        save_and_publish(app, track, lines, can_publish);
    }
}

fn done(app: &mut App, ui: &mut egui::Ui, accent: Color32) {
    let status = app.sync.status.lock().map(|s| s.clone()).unwrap_or_default();
    ui.add_space(20.0);
    ui.label(RichText::new("Letra salva!").size(20.0).strong().color(accent));
    ui.label("Ela já aparece no Halo e vai aparecer sempre que esta música tocar.");
    ui.add_space(12.0);
    match status {
        Publish::Off => {}
        Publish::Working => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Publicando no LRCLIB… (o desafio anti-spam pode levar alguns segundos)");
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
        }
        Publish::Done => {
            ui.label(RichText::new("Publicada no LRCLIB. Obrigado por contribuir!").color(accent));
        }
        Publish::Failed(e) => {
            ui.colored_label(Color32::from_rgb(255, 69, 58), format!("Não deu para publicar: {e}"));
            ui.label(RichText::new("A letra continua salva no seu computador.").color(ui.visuals().weak_text_color()));
        }
    }
    ui.add_space(16.0);
    if ui.button("Fechar").clicked() {
        app.sync.open = false;
    }
}

fn final_lines(ed: &Editor) -> Vec<(f32, String)> {
    ed.times.iter().zip(&ed.lines).map(|(t, l)| ((t + ed.offset).max(0.0), l.clone())).collect()
}

fn save_and_publish(app: &mut App, track: &Track, lines: Vec<(f32, String)>, can_publish: bool) {
    let lyrics = Lyrics { lines: lines.clone(), synced: true, source: "sua sincronização".into() };
    lyrics::store::save(track, &lyrics, true);
    log::info!("Letra sincronizada salva: \"{}\" — {} ({} linhas)", track.title, track.artist, lines.len());
    if let Some(m) = &app.media {
        m.send(Command::ReloadLyrics);
    }
    let ed = &mut app.sync;
    ed.step = Step::Done;
    if can_publish {
        app.settings.publish_lyrics = ed.publish; // lembra a escolha para a próxima
    }
    if !(ed.publish && can_publish) {
        *ed.status.lock().unwrap_or_else(|e| e.into_inner()) = Publish::Off;
        return;
    }
    *ed.status.lock().unwrap_or_else(|e| e.into_inner()) = Publish::Working;
    let (status, track) = (ed.status.clone(), track.clone());
    std::thread::spawn(move || {
        let result = lyrics::publish(&track, &lines);
        match &result {
            Ok(()) => log::info!("Publicada no LRCLIB: \"{}\" — {}", track.title, track.artist),
            Err(e) => log::warn!("Falha ao publicar no LRCLIB: {e}"),
        }
        *status.lock().unwrap_or_else(|e| e.into_inner()) = match result {
            Ok(()) => Publish::Done,
            Err(e) => Publish::Failed(e),
        };
    });
}

fn mmss(t: f32) -> String {
    let t = t.max(0.0);
    format!("{}:{:05.2}", (t / 60.0) as u32, t % 60.0)
}
