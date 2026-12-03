package com.victory.android;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.util.TypedValue;
import android.view.View;

import java.util.List;

/**
 * The floating HUD: a handful of monospace lines on a translucent panel.
 *
 * <p>It draws itself and nothing else - no children, no animation - so a HUD update
 * is one {@link #setContent} and one invalidate, twice a second. The stall warning
 * is drawn in the warning colour under the measurements, and it only exists when
 * the title has stopped presenting, which is the one thing about a live run that is
 * worth interrupting the panel for.
 */
final class HudView extends View {

    private final Paint text = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint panel = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF bounds = new RectF();
    private List<String> lines = List.of();
    private String stall;

    HudView(Context context) {
        super(context);
        text.setTypeface(Typeface.MONOSPACE);
        text.setTextSize(TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, 13,
            context.getResources().getDisplayMetrics()));
        text.setColor(Ui.TEXT);
        panel.setColor(Color.argb(170, 0, 0, 0));
    }

    void setTextSizeSp(float size) {
        text.setTextSize(TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, size,
            getResources().getDisplayMetrics()));
        requestLayout();
        invalidate();
    }

    void setContent(List<String> lines, String stall) {
        this.lines = lines;
        this.stall = stall;
        requestLayout();
        invalidate();
    }

    private float lineHeight() {
        Paint.FontMetrics metrics = text.getFontMetrics();
        return metrics.descent - metrics.ascent;
    }

    private int rows() {
        return lines.size() + (stall == null ? 0 : 1);
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        float widest = 0;
        for (String line : lines) {
            widest = Math.max(widest, text.measureText(line));
        }
        if (stall != null) {
            widest = Math.max(widest, text.measureText(stall));
        }
        float pad = Ui.dp(getContext(), 10);
        int width = (int) Math.ceil(widest + pad * 2);
        int height = (int) Math.ceil(lineHeight() * Math.max(1, rows()) + pad * 2);
        setMeasuredDimension(width, height);
    }

    @Override
    protected void onDraw(Canvas canvas) {
        float pad = Ui.dp(getContext(), 10);
        bounds.set(0, 0, getWidth(), getHeight());
        canvas.drawRoundRect(bounds, Ui.dp(getContext(), 8), Ui.dp(getContext(), 8), panel);
        Paint.FontMetrics metrics = text.getFontMetrics();
        float baseline = pad - metrics.ascent;
        for (String line : lines) {
            canvas.drawText(line, pad, baseline, text);
            baseline += lineHeight();
        }
        if (stall != null) {
            text.setColor(Ui.WARN);
            canvas.drawText(stall, pad, baseline, text);
            text.setColor(Ui.TEXT);
        }
    }
}
