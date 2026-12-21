package com.rustremote.desktop

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathBuilder
import androidx.compose.ui.graphics.vector.path
import androidx.compose.ui.unit.dp

/**
 * Lightweight zero-dependency Lucide stroke icon vectors (24x24, 2dp stroke, round caps/joins).
 */
object LucideIcons {
    private fun icon(name: String, block: ImageVector.Builder.() -> Unit): ImageVector =
        ImageVector.Builder(
            name = name,
            defaultWidth = 24.dp,
            defaultHeight = 24.dp,
            viewportWidth = 24f,
            viewportHeight = 24f,
        ).apply(block).build()

    private fun ImageVector.Builder.stroke(block: PathBuilder.() -> Unit) {
        path(
            fill = null,
            fillAlpha = 1f,
            stroke = SolidColor(Color.White),
            strokeAlpha = 1f,
            strokeLineWidth = 2f,
            strokeLineCap = StrokeCap.Round,
            strokeLineJoin = StrokeJoin.Round,
            strokeLineMiter = 4f,
            pathFillType = PathFillType.NonZero,
            pathBuilder = block,
        )
    }

    val Maximize2: ImageVector by lazy {
        icon("Maximize2") {
            stroke { moveTo(15f, 3f); lineTo(21f, 3f); lineTo(21f, 9f) }
            stroke { moveTo(9f, 21f); lineTo(3f, 21f); lineTo(3f, 15f) }
            stroke { moveTo(21f, 3f); lineTo(14f, 10f) }
            stroke { moveTo(3f, 21f); lineTo(10f, 14f) }
        }
    }

    val Minimize2: ImageVector by lazy {
        icon("Minimize2") {
            stroke { moveTo(4f, 14f); lineTo(10f, 14f); lineTo(10f, 20f) }
            stroke { moveTo(20f, 10f); lineTo(14f, 10f); lineTo(14f, 4f) }
            stroke { moveTo(14f, 10f); lineTo(21f, 3f) }
            stroke { moveTo(3f, 21f); lineTo(10f, 14f) }
        }
    }

    val RotateCcw: ImageVector by lazy {
        icon("RotateCcw") {
            stroke { moveTo(3f, 12f); arcTo(9f, 9f, 0f, true, false, 9f, 3.3f) }
            stroke { moveTo(3f, 3f); lineTo(3f, 8f); lineTo(8f, 8f) }
        }
    }

    val PanelRight: ImageVector by lazy {
        icon("PanelRight") {
            stroke {
                moveTo(5f, 3f); lineTo(19f, 3f); quadTo(21f, 3f, 21f, 5f)
                lineTo(21f, 19f); quadTo(21f, 21f, 19f, 21f)
                lineTo(5f, 21f); quadTo(3f, 21f, 3f, 19f)
                lineTo(3f, 5f); quadTo(3f, 3f, 5f, 3f); close()
            }
            stroke { moveTo(15f, 3f); lineTo(15f, 21f) }
        }
    }

    val Power: ImageVector by lazy {
        icon("Power") {
            stroke { moveTo(12f, 2f); lineTo(12f, 12f) }
            stroke { moveTo(18.4f, 6.6f); arcTo(9f, 9f, 0f, true, true, 5.6f, 6.6f) }
        }
    }

    val SlidersHorizontal: ImageVector by lazy {
        icon("SlidersHorizontal") {
            stroke { moveTo(21f, 4f); lineTo(14f, 4f) }
            stroke { moveTo(10f, 4f); lineTo(3f, 4f) }
            stroke { moveTo(21f, 12f); lineTo(12f, 12f) }
            stroke { moveTo(8f, 12f); lineTo(3f, 12f) }
            stroke { moveTo(21f, 20f); lineTo(16f, 20f) }
            stroke { moveTo(12f, 20f); lineTo(3f, 20f) }
            stroke { moveTo(14f, 2f); lineTo(14f, 6f) }
            stroke { moveTo(8f, 10f); lineTo(8f, 14f) }
            stroke { moveTo(16f, 18f); lineTo(16f, 22f) }
        }
    }

    val Hand: ImageVector by lazy {
        icon("Hand") {
            stroke { moveTo(18f, 11f); lineTo(18f, 6f); arcTo(2f, 2f, 0f, false, false, 14f, 6f); lineTo(14f, 10f) }
            stroke { moveTo(14f, 10f); lineTo(14f, 4f); arcTo(2f, 2f, 0f, false, false, 10f, 4f); lineTo(10f, 10f) }
            stroke { moveTo(10f, 10.5f); lineTo(10f, 6f); arcTo(2f, 2f, 0f, false, false, 6f, 6f); lineTo(6f, 14f) }
            stroke {
                moveTo(18f, 8f); arcTo(2f, 2f, 0f, true, true, 22f, 8f)
                lineTo(22f, 14f); arcTo(8f, 8f, 0f, false, true, 14f, 22f)
                lineTo(12f, 22f); quadTo(8f, 22f, 5.5f, 18.5f)
                lineTo(3.2f, 14.5f); arcTo(2f, 2f, 0f, false, true, 6.5f, 12.2f)
            }
        }
    }

    val ClipboardPaste: ImageVector by lazy {
        icon("ClipboardPaste") {
            stroke {
                moveTo(8f, 2f); lineTo(14f, 2f); lineTo(14f, 6f); lineTo(8f, 6f); close()
            }
            stroke {
                moveTo(8f, 4f); lineTo(6f, 4f); quadTo(4f, 4f, 4f, 6f)
                lineTo(4f, 18f); quadTo(4f, 20f, 6f, 20f); lineTo(10f, 20f)
            }
            stroke {
                moveTo(14f, 4f); lineTo(16f, 4f); quadTo(18f, 4f, 18f, 6f); lineTo(18f, 8f)
            }
            stroke {
                moveTo(13f, 11f); lineTo(19f, 11f); lineTo(21f, 13f)
                lineTo(21f, 20f); lineTo(13f, 20f); close()
            }
        }
    }

    val ClipboardCopy: ImageVector by lazy {
        icon("ClipboardCopy") {
            stroke {
                moveTo(9f, 2f); lineTo(15f, 2f); lineTo(15f, 6f); lineTo(9f, 6f); close()
            }
            stroke {
                moveTo(9f, 4f); lineTo(6f, 4f); quadTo(4f, 4f, 4f, 6f)
                lineTo(4f, 20f); quadTo(4f, 22f, 6f, 22f)
                lineTo(18f, 22f); quadTo(20f, 22f, 20f, 20f)
                lineTo(20f, 6f); quadTo(20f, 4f, 18f, 4f); lineTo(15f, 4f)
            }
            stroke { moveTo(11f, 14f); lineTo(21f, 14f) }
            stroke { moveTo(15f, 10f); lineTo(11f, 14f); lineTo(15f, 18f) }
        }
    }

    val FolderUp: ImageVector by lazy {
        icon("FolderUp") {
            stroke {
                moveTo(20f, 20f); lineTo(4f, 20f); quadTo(2f, 20f, 2f, 18f)
                lineTo(2f, 5f); quadTo(2f, 3f, 4f, 3f)
                lineTo(9f, 3f); lineTo(11f, 6f); lineTo(20f, 6f)
                quadTo(22f, 6f, 22f, 8f); lineTo(22f, 18f); quadTo(22f, 20f, 20f, 20f); close()
            }
            stroke { moveTo(12f, 10f); lineTo(12f, 16f) }
            stroke { moveTo(9f, 13f); lineTo(12f, 10f); lineTo(15f, 13f) }
        }
    }

    val ChevronUp: ImageVector by lazy {
        icon("ChevronUp") {
            stroke { moveTo(18f, 15f); lineTo(12f, 9f); lineTo(6f, 15f) }
        }
    }

    val ChevronDown: ImageVector by lazy {
        icon("ChevronDown") {
            stroke { moveTo(6f, 9f); lineTo(12f, 15f); lineTo(18f, 9f) }
        }
    }

    val X: ImageVector by lazy {
        icon("X") {
            stroke { moveTo(18f, 6f); lineTo(6f, 18f) }
            stroke { moveTo(6f, 6f); lineTo(18f, 18f) }
        }
    }

    val CornerDownLeft: ImageVector by lazy {
        icon("CornerDownLeft") {
            stroke { moveTo(9f, 10f); lineTo(4f, 15f); lineTo(9f, 20f) }
            stroke { moveTo(20f, 4f); lineTo(20f, 11f); quadTo(20f, 15f, 16f, 15f); lineTo(4f, 15f) }
        }
    }

    val Delete: ImageVector by lazy {
        icon("Delete") {
            stroke {
                moveTo(10f, 5f); lineTo(20f, 5f); quadTo(22f, 5f, 22f, 7f)
                lineTo(22f, 17f); quadTo(22f, 19f, 20f, 19f)
                lineTo(10f, 19f); lineTo(2f, 12f); close()
            }
            stroke { moveTo(18f, 9f); lineTo(12f, 15f) }
            stroke { moveTo(12f, 9f); lineTo(18f, 15f) }
        }
    }

    val Layers: ImageVector by lazy {
        icon("Layers") {
            stroke { moveTo(12f, 2f); lineTo(2f, 7f); lineTo(12f, 12f); lineTo(22f, 7f); close() }
            stroke { moveTo(2f, 12f); lineTo(12f, 17f); lineTo(22f, 12f) }
            stroke { moveTo(2f, 17f); lineTo(12f, 22f); lineTo(22f, 17f) }
        }
    }

    val Monitor: ImageVector by lazy {
        icon("Monitor") {
            stroke {
                moveTo(4f, 3f); lineTo(20f, 3f); quadTo(22f, 3f, 22f, 5f)
                lineTo(22f, 15f); quadTo(22f, 17f, 20f, 17f)
                lineTo(4f, 17f); quadTo(2f, 17f, 2f, 15f)
                lineTo(2f, 5f); quadTo(2f, 3f, 4f, 3f); close()
            }
            stroke { moveTo(8f, 21f); lineTo(16f, 21f) }
            stroke { moveTo(12f, 17f); lineTo(12f, 21f) }
        }
    }

    val Activity: ImageVector by lazy {
        icon("Activity") {
            stroke {
                moveTo(22f, 12f); lineTo(18f, 12f); lineTo(15f, 21f)
                lineTo(9f, 3f); lineTo(6f, 12f); lineTo(2f, 12f)
            }
        }
    }

    val Keyboard: ImageVector by lazy {
        icon("Keyboard") {
            stroke {
                moveTo(4f, 4f); lineTo(20f, 4f); quadTo(22f, 4f, 22f, 6f)
                lineTo(22f, 18f); quadTo(22f, 20f, 20f, 20f)
                lineTo(4f, 20f); quadTo(2f, 20f, 2f, 18f)
                lineTo(2f, 6f); quadTo(2f, 4f, 4f, 4f); close()
            }
            stroke { moveTo(7f, 16f); lineTo(17f, 16f) }
            stroke { moveTo(6f, 8f); lineTo(6.01f, 8f) }
            stroke { moveTo(10f, 8f); lineTo(10.01f, 8f) }
            stroke { moveTo(14f, 8f); lineTo(14.01f, 8f) }
            stroke { moveTo(18f, 8f); lineTo(18.01f, 8f) }
            stroke { moveTo(8f, 12f); lineTo(8.01f, 12f) }
            stroke { moveTo(12f, 12f); lineTo(12.01f, 12f) }
            stroke { moveTo(16f, 12f); lineTo(16.01f, 12f) }
        }
    }

    val Pencil: ImageVector by lazy {
        icon("Pencil") {
            stroke { moveTo(17f, 3f); lineTo(21f, 7f); lineTo(7f, 21f); lineTo(3f, 21f); lineTo(3f, 17f); close() }
        }
    }

    val Trash2: ImageVector by lazy {
        icon("Trash2") {
            stroke { moveTo(3f, 6f); lineTo(21f, 6f) }
            stroke { moveTo(19f, 6f); lineTo(19f, 20f); quadTo(19f, 22f, 17f, 22f); lineTo(7f, 22f); quadTo(5f, 22f, 5f, 20f); lineTo(5f, 6f) }
            stroke { moveTo(8f, 6f); lineTo(8f, 4f); quadTo(8f, 2f, 10f, 2f); lineTo(14f, 2f); quadTo(16f, 2f, 16f, 4f); lineTo(16f, 6f) }
            stroke { moveTo(10f, 11f); lineTo(10f, 17f) }
            stroke { moveTo(14f, 11f); lineTo(14f, 17f) }
        }
    }

    val Volume2: ImageVector by lazy {
        icon("Volume2") {
            stroke { moveTo(11f, 5f); lineTo(6f, 9f); lineTo(2f, 9f); lineTo(2f, 15f); lineTo(6f, 15f); lineTo(11f, 19f); close() }
            stroke { moveTo(15.54f, 8.46f); arcTo(5f, 5f, 0f, false, true, 15.54f, 15.54f) }
            stroke { moveTo(19.07f, 4.93f); arcTo(10f, 10f, 0f, false, true, 19.07f, 19.07f) }
        }
    }

    val VolumeX: ImageVector by lazy {
        icon("VolumeX") {
            stroke { moveTo(11f, 5f); lineTo(6f, 9f); lineTo(2f, 9f); lineTo(2f, 15f); lineTo(6f, 15f); lineTo(11f, 19f); close() }
            stroke { moveTo(22f, 9f); lineTo(16f, 15f) }
            stroke { moveTo(16f, 9f); lineTo(22f, 15f) }
        }
    }

    val Camera: ImageVector by lazy {
        icon("Camera") {
            stroke {
                moveTo(14.5f, 4f); lineTo(9.5f, 4f); lineTo(7.5f, 7f); lineTo(4f, 7f)
                quadTo(2f, 7f, 2f, 9f); lineTo(2f, 18f); quadTo(2f, 20f, 4f, 20f)
                lineTo(20f, 20f); quadTo(22f, 20f, 22f, 18f); lineTo(22f, 9f)
                quadTo(22f, 7f, 20f, 7f); lineTo(16.5f, 7f); close()
            }
            stroke { moveTo(12f, 10f); arcTo(3f, 3f, 0f, true, true, 11.99f, 10f); close() }
        }
    }

    val Mic: ImageVector by lazy {
        icon("Mic") {
            stroke {
                moveTo(12f, 2f); quadTo(15f, 2f, 15f, 5f); lineTo(15f, 10f)
                quadTo(15f, 13f, 12f, 13f); quadTo(9f, 13f, 9f, 10f)
                lineTo(9f, 5f); quadTo(9f, 2f, 12f, 2f); close()
            }
            stroke { moveTo(19f, 10f); arcTo(7f, 7f, 0f, false, true, 5f, 10f) }
            stroke { moveTo(12f, 17f); lineTo(12f, 22f) }
            stroke { moveTo(8f, 22f); lineTo(16f, 22f) }
        }
    }
}
