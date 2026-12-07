package app.memelib.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.memelib.model.TagId

/** Type a new tag or tap one already in use. The name is cleaned by [TagId.parse] when it is used, not here. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun TagDialog(subtitle: String, suggestions: List<TagId>, onConfirm: (TagId) -> Unit, onDismiss: () -> Unit) {
  var text by remember { mutableStateOf("") }
  val parsed = TagId.parseOrNull(text)
  AlertDialog(
    onDismissRequest = onDismiss,
    title = { Text("加標籤") },
    text = {
      Column {
        Text(subtitle, style = androidx.compose.material3.MaterialTheme.typography.bodyMedium)
        OutlinedTextField(
          value = text, onValueChange = { text = it }, singleLine = true,
          modifier = Modifier.fillMaxWidth().padding(top = 12.dp), placeholder = { Text("例如：上班") },
          keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
          keyboardActions = KeyboardActions(onDone = { parsed?.let(onConfirm) }),
        )
        if (suggestions.isNotEmpty()) {
          FlowRow(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            suggestions.take(8).forEach { t -> AssistChip(onClick = { onConfirm(t) }, label = { Text("#${t.name}") }) }
          }
        }
      }
    },
    confirmButton = { TextButton({ parsed?.let(onConfirm) }, enabled = parsed != null) { Text("加上") } },
    dismissButton = { TextButton(onDismiss) { Text("取消") } },
  )
}

@Composable
fun ConfirmDialog(title: String, body: String, confirm: String, onConfirm: () -> Unit, onDismiss: () -> Unit) {
  AlertDialog(
    onDismissRequest = onDismiss,
    title = { Text(title) },
    text = { Text(body) },
    confirmButton = { TextButton(onConfirm) { Text(confirm) } },
    dismissButton = { TextButton(onDismiss) { Text("取消") } },
  )
}
