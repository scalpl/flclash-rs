//! mitm_exchange_detail.dart's view of a captured request, as the sheet's
//! Slint model.
use crate::connection_log::Tracker;
use crate::http_ui::millis_text;
use crate::i18n::tf;
use crate::mitm::detail::{Body, BodyState, Detail, Row, Side};
use crate::{AppWindow, ConnTone, ExchangeBody, ExchangeField, ExchangeRule, ExchangeSide, ExchangeView};
use slint::{ModelRc, VecModel};

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn fields(rows: &[Row]) -> ModelRc<ExchangeField> {
    model(
        rows.iter()
            .map(|r| ExchangeField { title: r.title.as_str().into(), value: r.value.as_str().into(), stacked: r.stacked, tone: r.tone.into() })
            .collect(),
    )
}

fn body(of: &Body) -> ExchangeBody {
    let picture = of
        .image
        .as_ref()
        .map(|i| slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&i.rgba, i.width, i.height)))
        .unwrap_or_default();
    ExchangeBody {
        state: match of.state {
            BodyState::Pending => "pending",
            BodyState::NotKept => "missing",
            BodyState::Text => "text",
            BodyState::Image => "image",
            BodyState::Binary => "binary",
        }
        .into(),
        caption: of.caption.as_str().into(),
        preview: of.preview.as_str().into(),
        cut: of.cut,
        kept: of.kept.as_str().into(),
        picture,
        footer: of.footer.as_str().into(),
    }
}

fn side(of: &Side) -> ExchangeSide {
    ExchangeSide { headers: fields(&of.headers), body: of.body.as_ref().map(body).unwrap_or_default(), empty: of.empty.as_str().into() }
}

pub fn view(detail: &Detail) -> ExchangeView {
    let (waiting, total) = detail.timing.unwrap_or_default();
    ExchangeView {
        method: detail.method.as_str().into(),
        path: detail.path.as_str().into(),
        labels: model(detail.labels.iter().map(|(text, tone)| ConnTone { text: text.as_str().into(), tone: (*tone).into() }).collect()),
        info: fields(&detail.info),
        rules: model(
            detail
                .rules
                .iter()
                .map(|r| ExchangeRule {
                    title: r.title.as_str().into(),
                    detail: r.detail.as_str().into(),
                    labels: model(r.labels.iter().map(|l| l.as_str().into()).collect()),
                })
                .collect(),
        ),
        timed: detail.timing.is_some(),
        share: if total > 0 { waiting as f32 / total as f32 } else { 0.0 },
        total: millis_text(total).into(),
        waiting: tf("等待响应 {}", &[&millis_text(waiting)]).into(),
        receiving: tf("接收 {}", &[&millis_text(total - waiting)]).into(),
        request: side(&detail.request),
        response: side(&detail.response),
    }
}

/// RelatedConnections: the connection the request ran on, with its app's icon file.
pub fn related(window: &AppWindow, connection: Option<&(Tracker, Option<String>)>) {
    let rows = connection
        .map(|(tracker, icon)| {
            let mut row = crate::connections_ui::related_row(tracker, chrono::Utc::now());
            if let Some(image) = icon.as_ref().and_then(|file| slint::Image::load_from_path(std::path::Path::new(file)).ok()) {
                (row.icon, row.has_icon) = (image, true);
            }
            row
        })
        .into_iter()
        .collect();
    window.set_mitm_detail_related(model(rows));
}
