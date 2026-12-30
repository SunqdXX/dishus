package org.dishus.app.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

// Icons from Material Icons (Apache 2.0) that material-icons-core lacks; the extended set is a
// large dependency for two paths. Outlined, like every icon in the app.
private fun icon(name: String, path: String) = ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f)
    .addPath(addPathNodes(path), fill = SolidColor(Color.Black), pathFillType = PathFillType.EvenOdd)
    .build()

/** The app's own: 2 px round strokes, the weight of Material's outlined set. */
private fun strokes(name: String, path: String) = ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f)
    .addPath(
        addPathNodes(path), stroke = SolidColor(Color.Black), strokeLineWidth = 2f,
        strokeLineCap = StrokeCap.Round, strokeLineJoin = StrokeJoin.Round,
    )
    .build()

val Terminal = strokes("Terminal", "M5,7l5,5l-5,5M13,17h6")
val ScanFrame = strokes(
    "ScanFrame",
    "M4,8V6a2,2 0 0 1 2,-2h2M16,4h2a2,2 0 0 1 2,2v2M20,16v2a2,2 0 0 1 -2,2h-2M8,20H6a2,2 0 0 1 -2,-2v-2M8,12h8",
)
val LinkIcon = strokes("LinkIcon", "M10,8H7a4,4 0 0 0 0,8h3M14,8h3a4,4 0 0 1 0,8h-3M9,12h6")

val SoundOn = icon(
    "SoundOn",
    "M3,9v6h4l5,5V4L7,9H3zM10,8.83v6.34L7.83,13H5v-2h2.83L10,8.83zM16.5,12c0,-1.77 -1.02,-3.29 -2.5,-4.03v8.05c1.48,-0.73 2.5,-2.25 2.5,-4.02z" +
        "M14,3.23v2.06c2.89,0.86 5,3.54 5,6.71s-2.11,5.85 -5,6.71v2.06c4.01,-0.91 7,-4.49 7,-8.77s-2.99,-7.86 -7,-8.77z",
)

val SoundOff = icon(
    "SoundOff",
    "M4.34,2.93L2.93,4.34 7.29,8.7 7,9H3v6h4l5,5v-6.59l4.18,4.18c-0.65,0.49 -1.38,0.88 -2.18,1.11v2.06" +
        "c1.34,-0.3 2.57,-0.92 3.61,-1.75l2.05,2.05 1.41,-1.41L4.34,2.93zM10,15.17L7.83,13H5v-2h2.83l0.88,-0.88L10,11.41v3.76z" +
        "M19,12c0,0.82 -0.15,1.61 -0.41,2.34l1.53,1.53c0.56,-1.17 0.88,-2.48 0.88,-3.87 0,-4.28 -2.99,-7.86 -7,-8.77v2.06" +
        "c2.89,0.86 5,3.54 5,6.71zM12,4l-1.88,1.88L12,7.76zM16.5,12c0,-1.77 -1.02,-3.29 -2.5,-4.03v1.79l2.48,2.48c0.01,-0.08 0.02,-0.16 0.02,-0.24z",
)
