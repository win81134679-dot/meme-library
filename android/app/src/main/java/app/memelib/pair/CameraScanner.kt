package app.memelib.pair

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ExperimentalGetImage
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.mlkit.vision.barcode.BarcodeScannerOptions
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.common.InputImage
import java.util.concurrent.Executors

/**
 * Live camera preview that reads QR codes with ML Kit (bundled model, works offline). Every QR code seen is handed to
 * [onScanned] as raw text; deciding whether it is a pairing code, and not asking twice, is the caller's job.
 */
@androidx.annotation.OptIn(ExperimentalGetImage::class)
@Composable
fun CameraScanner(onScanned: (String) -> Unit, modifier: Modifier = Modifier, onUseCode: () -> Unit = {}) {
  val context = LocalContext.current
  var granted by remember { mutableStateOf(ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) }
  var asked by remember { mutableStateOf(false) }
  val request = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted = it; asked = true }
  if (!granted) {
    Column(modifier.padding(24.dp), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally) {
      Text(
        if (asked) "沒有相機權限，掃不了 QR 碼。可以到系統設定打開，或改用 6 碼輸入。" else "掃 QR 碼需要用到相機",
        style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center,
      )
      TextButton({ request.launch(Manifest.permission.CAMERA) }) { Text("允許使用相機") }
      TextButton(onUseCode) { Text("改用 6 碼輸入") }
    }
    return
  }

  val lifecycle = LocalLifecycleOwner.current
  val latest by rememberUpdatedState(onScanned)
  val executor = remember { Executors.newSingleThreadExecutor() }
  val scanner = remember { BarcodeScanning.getClient(BarcodeScannerOptions.Builder().setBarcodeFormats(Barcode.FORMAT_QR_CODE).build()) }
  DisposableEffect(Unit) {
    onDispose {
      scanner.close()
      executor.shutdown()
    }
  }
  AndroidView(
    modifier = modifier.fillMaxSize(),
    factory = { ctx ->
      val view = PreviewView(ctx).apply { scaleType = PreviewView.ScaleType.FILL_CENTER }
      val future = ProcessCameraProvider.getInstance(ctx)
      future.addListener({
        val provider = future.get()
        val preview = Preview.Builder().build().also { it.surfaceProvider = view.surfaceProvider }
        val analysis = ImageAnalysis.Builder().setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST).build()
        analysis.setAnalyzer(executor) { proxy ->
          val image = proxy.image
          if (image == null) {
            proxy.close()
          } else {
            scanner.process(InputImage.fromMediaImage(image, proxy.imageInfo.rotationDegrees))
              .addOnSuccessListener { codes -> codes.firstNotNullOfOrNull { it.rawValue }?.let { latest(it) } }
              .addOnCompleteListener { proxy.close() }
          }
        }
        provider.unbindAll()
        provider.bindToLifecycle(lifecycle, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
      }, ContextCompat.getMainExecutor(ctx))
      view
    },
    onRelease = { view -> ProcessCameraProvider.getInstance(view.context).get().unbindAll() },
  )
}
