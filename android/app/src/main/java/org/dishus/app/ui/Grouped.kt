package org.dishus.app.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import org.dishus.app.R

/** The mark: a "D" sending a signal, on a monitor. */
@Composable
fun Logo(size: Dp, color: Color = P.label) {
    Image(painterResource(R.drawable.ic_logo), null, Modifier.size(size), colorFilter = ColorFilter.tint(color))
}

/** Mark plus the DISHUS wordmark, small, for the top of a screen. */
@Composable
fun Brand(modifier: Modifier = Modifier) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        Logo(26.dp)
        Spacer(Modifier.width(8.dp))
        Wordmark(14)
    }
}

@Composable
fun Wordmark(sizeSp: Int, color: Color = P.label) {
    Text("DISHUS", color = color, fontFamily = Geist, fontSize = sizeSp.sp, fontWeight = FontWeight.Bold, letterSpacing = 0.14.em, maxLines = 1)
}

/** A card of rows, with an optional quiet header above and a note under it. */
@Composable
fun Section(
    header: String? = null,
    footer: String? = null,
    modifier: Modifier = Modifier,
    footerColor: Color? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(modifier.fillMaxWidth().padding(bottom = 28.dp)) {
        header?.let {
            Text(it, style = MaterialTheme.typography.labelMedium, color = P.secondary, modifier = Modifier.padding(start = 4.dp, bottom = 8.dp))
        }
        Column(
            Modifier.fillMaxWidth().clip(MaterialTheme.shapes.medium).background(P.row)
                .border(0.5.dp, P.border, MaterialTheme.shapes.medium),
            content = content,
        )
        footer?.let {
            Text(
                it, style = MaterialTheme.typography.bodySmall, color = footerColor ?: P.secondary,
                modifier = Modifier.padding(start = 4.dp, end = 4.dp, top = 8.dp),
            )
        }
    }
}

/** Hairline between two rows of a card. */
@Composable
fun RowDivider() {
    Box(Modifier.padding(start = 16.dp).fillMaxWidth().height(0.5.dp).background(P.separator))
}

/**
 * A row: title, optional subtitle, optional value on the right. [chevron] when it opens
 * something, [destructive] for the one row that removes or ends something.
 */
@Composable
fun ListRow(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    subtitleColor: Color? = null,
    value: String? = null,
    destructive: Boolean = false,
    chevron: Boolean = false,
    enabled: Boolean = true,
    onClick: (() -> Unit)? = null,
    leading: (@Composable () -> Unit)? = null,
    trailing: (@Composable RowScope.() -> Unit)? = null,
) {
    Row(
        modifier.fillMaxWidth().heightIn(min = 52.dp)
            .then(if (onClick != null) Modifier.clickable(enabled = enabled, onClick = onClick) else Modifier)
            .padding(start = 16.dp, end = if (trailing != null) 4.dp else 16.dp, top = 10.dp, bottom = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        leading?.let { it(); Spacer(Modifier.width(14.dp)) }
        Column(Modifier.weight(1f)) {
            Text(
                title, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis,
                color = when {
                    !enabled -> P.tertiary
                    destructive -> P.accent
                    else -> P.label
                },
            )
            subtitle?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = subtitleColor ?: P.secondary, maxLines = 3, overflow = TextOverflow.Ellipsis)
            }
        }
        value?.let {
            Text(it, style = MaterialTheme.typography.bodyMedium, color = P.secondary, maxLines = 1, modifier = Modifier.padding(start = 12.dp))
        }
        if (chevron) Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, null, tint = P.tertiary, modifier = Modifier.padding(start = 4.dp))
        trailing?.invoke(this)
    }
}

/** A row with a switch; the whole row toggles. */
@Composable
fun SwitchRow(title: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 52.dp)
            .toggleable(checked, role = Role.Switch, onValueChange = onChange)
            .padding(horizontal = 16.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(title, style = MaterialTheme.typography.bodyLarge, color = P.label, modifier = Modifier.weight(1f))
        Spacer(Modifier.width(12.dp))
        Switch(
            checked, onCheckedChange = null,
            colors = SwitchDefaults.colors(
                checkedThumbColor = Color.Black, checkedTrackColor = P.label, checkedBorderColor = P.label,
                uncheckedThumbColor = P.secondary, uncheckedTrackColor = P.fill, uncheckedBorderColor = P.tertiary,
            ),
        )
    }
}

/** Segmented control: a dark track, the chosen segment raised on it. */
@Composable
fun <T> Segmented(options: List<Pair<String, T>>, selected: T, modifier: Modifier = Modifier, onPick: (T) -> Unit) {
    Row(
        modifier.fillMaxWidth().height(48.dp).clip(RoundedCornerShape(11.dp)).background(P.fill).padding(horizontal = 3.dp),
        horizontalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        for ((label, v) in options) {
            val on = v == selected
            Box(
                // The whole height takes the tap; the raised part is a little smaller.
                Modifier.weight(1f).height(48.dp).selectable(on, role = Role.Tab, onClick = { onPick(v) })
                    .padding(vertical = 3.dp).clip(RoundedCornerShape(8.dp))
                    .background(if (on) P.thumb else Color.Transparent),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label, style = MaterialTheme.typography.labelMedium, color = if (on) P.label else P.secondary,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/** A titled segmented control inside a [Section]. */
@Composable
fun <T> SegmentedRow(title: String, options: List<Pair<String, T>>, selected: T, onPick: (T) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp)) {
        Text(title, style = MaterialTheme.typography.bodyMedium, color = P.secondary)
        Spacer(Modifier.height(8.dp))
        Segmented(options, selected, onPick = onPick)
    }
}

/** The one strong button of a screen: white on black. */
@Composable
fun PrimaryButton(text: String, enabled: Boolean = true, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Box(
        modifier.fillMaxWidth().height(52.dp).clip(MaterialTheme.shapes.medium)
            .background(if (enabled) P.label else P.fill)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Text(text, style = MaterialTheme.typography.labelLarge, color = if (enabled) Color.Black else P.tertiary)
    }
}

/** Quiet text button. */
@Composable
fun QuietButton(text: String, modifier: Modifier = Modifier, color: Color = P.label, onClick: () -> Unit) {
    Box(
        modifier.heightIn(min = 48.dp).clip(RoundedCornerShape(10.dp)).clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 14.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(text, style = MaterialTheme.typography.labelLarge, color = color)
    }
}

/** Translucent black with a hairline: for controls floating over the PC picture. */
fun Modifier.glass(p: Palette, shape: RoundedCornerShape = RoundedCornerShape(50)) =
    this.clip(shape).background(p.glass).border(0.5.dp, p.glassBorder, shape)

/** Small outlined pill, for compact actions inside a row (touch area 48 dp tall). */
@Composable
fun PillButton(text: String, onClick: () -> Unit) {
    Box(Modifier.heightIn(min = 48.dp).clickable(role = Role.Button, onClick = onClick), contentAlignment = Alignment.Center) {
        Box(
            Modifier.height(34.dp).border(0.5.dp, P.tertiary, RoundedCornerShape(50)).padding(horizontal = 14.dp),
            contentAlignment = Alignment.Center,
        ) {
            Text(text, style = MaterialTheme.typography.labelMedium, color = P.label, maxLines = 1)
        }
    }
}

/** The PC symbol in front of a PC's row. */
@Composable
fun PcIcon() {
    Image(painterResource(R.drawable.ic_pc), null, Modifier.size(24.dp), colorFilter = ColorFilter.tint(P.secondary))
}
