package io.cccc.companion.ui.pairing

import android.graphics.ImageFormat
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import java.nio.ByteBuffer
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * 原生 CameraX + ZXing QR 码扫描视图（不依赖 Google Play 服务）。
 */
@Composable
fun QrScannerView(
    onQrDetected: (String) -> Unit,
    modifier: Modifier = Modifier
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val executor = remember { Executors.newSingleThreadExecutor() }
    val detected = remember { AtomicBoolean(false) }
    val disposed = remember { AtomicBoolean(false) }
    val boundProvider = remember { AtomicReference<ProcessCameraProvider?>(null) }
    val accent = MaterialTheme.colorScheme.primary

    DisposableEffect(Unit) {
        onDispose {
            disposed.set(true)
            runCatching { boundProvider.getAndSet(null)?.unbindAll() }
            executor.shutdown()
        }
    }

    val infiniteTransition = rememberInfiniteTransition(label = "qr_scan_line")
    val scanProgress by infiniteTransition.animateFloat(
        initialValue = 0f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis = 2200, easing = LinearEasing),
            repeatMode = RepeatMode.Reverse
        ),
        label = "scan_progress"
    )

    Box(modifier = modifier) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                val previewView = PreviewView(ctx)
                val cameraProviderFuture = ProcessCameraProvider.getInstance(ctx)
                cameraProviderFuture.addListener({
                    val provider = runCatching { cameraProviderFuture.get() }.getOrNull()
                        ?: return@addListener
                    if (disposed.get()) {
                        runCatching { provider.unbindAll() }
                        return@addListener
                    }
                    boundProvider.set(provider)
                    val preview = Preview.Builder().build().also {
                        it.surfaceProvider = previewView.surfaceProvider
                    }
                    val analysis = ImageAnalysis.Builder()
                        .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                        .build()
                        .also { imageAnalysis ->
                            imageAnalysis.setAnalyzer(
                                executor,
                                ZxingQrAnalyzer { code ->
                                    if (detected.compareAndSet(false, true)) {
                                        ContextCompat.getMainExecutor(ctx).execute {
                                            onQrDetected(code)
                                        }
                                    }
                                }
                            )
                        }
                    runCatching {
                        provider.unbindAll()
                        provider.bindToLifecycle(
                            lifecycleOwner,
                            CameraSelector.DEFAULT_BACK_CAMERA,
                            preview,
                            analysis
                        )
                    }
                }, ContextCompat.getMainExecutor(ctx))
                previewView
            }
        )

        // 克制的取景框与柔和扫描线
        Canvas(modifier = Modifier.fillMaxSize()) {
            val frameSize = size.minDimension * 0.66f
            val left = (size.width - frameSize) / 2f
            val top = (size.height - frameSize) / 2f
            val radius = 20.dp.toPx()

            drawRoundRect(
                color = Color.White.copy(alpha = 0.85f),
                topLeft = Offset(left, top),
                size = Size(frameSize, frameSize),
                cornerRadius = CornerRadius(radius, radius),
                style = Stroke(width = 2.dp.toPx())
            )

            val lineY = top + 16.dp.toPx() + (frameSize - 32.dp.toPx()) * scanProgress
            drawLine(
                color = accent,
                start = Offset(left + 18.dp.toPx(), lineY),
                end = Offset(left + frameSize - 18.dp.toPx(), lineY),
                strokeWidth = 2.5.dp.toPx()
            )
        }
    }
}

internal data class LuminanceFrame(
    val data: ByteArray,
    val width: Int,
    val height: Int
)

/**
 * 纯 JVM YUV Y 平面紧致提取与顺时针旋转工具：
 * 正确跳过硬件行对齐填充（rowStride > width）及非连续 pixelStride，避免扫码画面斜切。
 */
internal object YuvLuminanceExtractor {
    fun extractTightY(
        buffer: ByteBuffer,
        width: Int,
        height: Int,
        rowStride: Int,
        pixelStride: Int
    ): ByteArray {
        require(width > 0 && height > 0) { "invalid frame size: ${width}x$height" }
        require(rowStride > 0 && pixelStride > 0) { "invalid stride: row=$rowStride pixel=$pixelStride" }
        val dup = buffer.duplicate()
        val remaining = dup.remaining()
        val bytes = ByteArray(remaining)
        dup.get(bytes)
        return extractTightY(bytes, width, height, rowStride, pixelStride)
    }

    fun extractTightY(
        source: ByteArray,
        width: Int,
        height: Int,
        rowStride: Int,
        pixelStride: Int
    ): ByteArray {
        require(width > 0 && height > 0) { "invalid frame size: ${width}x$height" }
        require(rowStride > 0 && pixelStride > 0) { "invalid stride: row=$rowStride pixel=$pixelStride" }
        val output = ByteArray(width * height)
        if (pixelStride == 1 && rowStride == width && source.size >= output.size) {
            System.arraycopy(source, 0, output, 0, output.size)
            return output
        }
        for (row in 0 until height) {
            val rowStart = row * rowStride
            val destStart = row * width
            if (rowStart >= source.size) break
            if (pixelStride == 1) {
                val copyLen = minOf(width, source.size - rowStart)
                System.arraycopy(source, rowStart, output, destStart, copyLen)
            } else {
                for (col in 0 until width) {
                    val srcIdx = rowStart + col * pixelStride
                    if (srcIdx >= source.size) break
                    output[destStart + col] = source[srcIdx]
                }
            }
        }
        return output
    }

    fun rotateClockwise(
        tightY: ByteArray,
        width: Int,
        height: Int,
        rotationDegrees: Int
    ): LuminanceFrame {
        val normalized = ((rotationDegrees % 360) + 360) % 360
        return when (normalized) {
            90 -> {
                val out = ByteArray(width * height)
                for (y in 0 until height) {
                    for (x in 0 until width) {
                        out[x * height + (height - 1 - y)] = tightY[y * width + x]
                    }
                }
                LuminanceFrame(out, height, width)
            }
            180 -> {
                val out = ByteArray(width * height)
                val last = width * height - 1
                for (i in tightY.indices) {
                    out[last - i] = tightY[i]
                }
                LuminanceFrame(out, width, height)
            }
            270 -> {
                val out = ByteArray(width * height)
                for (y in 0 until height) {
                    for (x in 0 until width) {
                        out[(width - 1 - x) * height + y] = tightY[y * width + x]
                    }
                }
                LuminanceFrame(out, height, width)
            }
            else -> LuminanceFrame(tightY, width, height)
        }
    }

    fun extractAndRotate(
        buffer: ByteBuffer,
        width: Int,
        height: Int,
        rowStride: Int,
        pixelStride: Int,
        rotationDegrees: Int
    ): LuminanceFrame {
        val tight = extractTightY(buffer, width, height, rowStride, pixelStride)
        return rotateClockwise(tight, width, height, rotationDegrees)
    }
}

private class ZxingQrAnalyzer(
    private val onResult: (String) -> Unit
) : ImageAnalysis.Analyzer {

    private val reader = MultiFormatReader().apply {
        setHints(
            mapOf(
                DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE),
                DecodeHintType.TRY_HARDER to true
            )
        )
    }

    override fun analyze(image: ImageProxy) {
        try {
            if (image.format != ImageFormat.YUV_420_888) return
            val yPlane = image.planes[0]
            val frame = YuvLuminanceExtractor.extractAndRotate(
                buffer = yPlane.buffer,
                width = image.width,
                height = image.height,
                rowStride = yPlane.rowStride,
                pixelStride = yPlane.pixelStride,
                rotationDegrees = image.imageInfo.rotationDegrees
            )

            val source = PlanarYUVLuminanceSource(
                frame.data,
                frame.width,
                frame.height,
                0,
                0,
                frame.width,
                frame.height,
                false
            )
            val bitmap = BinaryBitmap(HybridBinarizer(source))
            val decoded = runCatching { reader.decodeWithState(bitmap) }.getOrNull()
            if (decoded != null && decoded.text.isNotBlank()) {
                onResult(decoded.text)
            }
        } finally {
            reader.reset()
            image.close()
        }
    }
}
