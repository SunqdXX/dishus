package org.dishus.app.ui

import androidx.biometric.BiometricManager
import androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_STRONG
import androidx.biometric.BiometricPrompt
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.dishus.app.DishusApp
import uniffi.dishus_core.DishusException
import javax.crypto.Cipher

@Composable
fun LockScreen(app: DishusApp, activity: FragmentActivity) {
    val creating = !app.vault.exists()
    var pw by remember { mutableStateOf("") }
    var pw2 by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var offerBiometric by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val canBio = BiometricManager.from(activity).canAuthenticate(BIOMETRIC_STRONG) == BiometricManager.BIOMETRIC_SUCCESS

    fun finishUnlock(password: String) {
        busy = true; error = null
        scope.launch {
            val res = withContext(Dispatchers.Default) {
                runCatching {
                    if (creating) app.vault.save(app.core.createVault(password))
                    else app.core.unlock(password, app.vault.load())
                }
            }
            busy = false
            res.onSuccess {
                if (creating && canBio) offerBiometric = true else app.markUnlocked()
            }.onFailure { e ->
                error = when (e) {
                    is DishusException.WrongPassword -> "Wrong password"
                    is DishusException -> e.message ?: "Error"
                    else -> "Could not open the key store: ${e.message}"
                }
            }
        }
    }

    fun biometricUnlock() {
        val cipher = app.vault.biometricDecryptCipher()
        if (cipher == null) {
            error = "Biometric key was invalidated (enrolment changed). Use your password."
            app.vault.disableBiometric()
            return
        }
        prompt(activity, cipher, "Unlock DiShus") { c -> finishUnlock(app.vault.biometricLoad(c)) }
    }

    LaunchedEffect(Unit) {
        if (!creating && app.vault.biometricEnabled()) biometricUnlock()
    }

    Column(
        // Scrolls when it doesn't fit: landscape, or with the keyboard up.
        Modifier.fillMaxSize().background(P.bg).safeDrawingPadding().verticalScroll(rememberScrollState())
            .padding(horizontal = 28.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Logo(72.dp)
        Spacer(Modifier.height(18.dp))
        Wordmark(20)
        Spacer(Modifier.height(40.dp))
        if (offerBiometric) {
            Text(
                "Unlock with your fingerprint too?", style = MaterialTheme.typography.headlineSmall,
                color = P.label, textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(32.dp))
            PrimaryButton("Turn on") {
                val enc = app.vault.biometricEncryptCipher()
                prompt(activity, enc, "Enable biometric unlock") { c ->
                    app.vault.biometricStore(c, pw); pw = ""; pw2 = ""; app.markUnlocked()
                }
            }
            QuietButton("Not now", color = P.secondary) { pw = ""; pw2 = ""; app.markUnlocked() }
            return@Column
        }
        Text(
            if (creating) "Choose a password. It locks this phone's key, and it can't be recovered."
            else "Enter your password",
            style = MaterialTheme.typography.bodyMedium, color = P.secondary, textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(28.dp))
        val fieldColors = TextFieldDefaults.colors(
            focusedContainerColor = P.row, unfocusedContainerColor = P.row, disabledContainerColor = P.row,
            focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
        )
        fun passwordKeys(action: ImeAction) =
            KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false, imeAction = action)
        val ready = !busy && pw.length >= 8 && (!creating || pw == pw2)
        val submit = KeyboardActions(onDone = { if (ready) finishUnlock(pw) })
        Column(
            Modifier.fillMaxWidth().clip(MaterialTheme.shapes.medium).background(P.row)
                .border(0.5.dp, P.border, MaterialTheme.shapes.medium),
        ) {
            TextField(
                value = pw, onValueChange = { pw = it }, placeholder = { Text("Password", color = P.secondary) },
                singleLine = true, visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = passwordKeys(if (creating) ImeAction.Next else ImeAction.Done), keyboardActions = submit,
                colors = fieldColors, modifier = Modifier.fillMaxWidth(),
            )
            if (creating) {
                RowDivider()
                TextField(
                    value = pw2, onValueChange = { pw2 = it }, placeholder = { Text("Repeat password", color = P.secondary) },
                    singleLine = true, visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = passwordKeys(ImeAction.Done), keyboardActions = submit,
                    colors = fieldColors, modifier = Modifier.fillMaxWidth(),
                )
            }
        }
        val hint = when {
            error != null -> error
            creating && pw.isNotEmpty() && pw.length < 8 -> "At least 8 characters"
            else -> null
        }
        hint?.let {
            Text(
                it, style = MaterialTheme.typography.bodySmall, color = if (error != null) P.accent else P.secondary,
                modifier = Modifier.fillMaxWidth().padding(start = 16.dp, top = 6.dp),
            )
        }
        Spacer(Modifier.height(24.dp))
        PrimaryButton(
            if (busy) "Deriving key…" else if (creating) "Create" else "Unlock",
            enabled = ready,
        ) { finishUnlock(pw) }
        if (!creating && app.vault.biometricEnabled()) {
            Spacer(Modifier.height(4.dp))
            QuietButton("Use fingerprint", color = P.secondary) { biometricUnlock() }
        }
    }
}

private fun prompt(activity: FragmentActivity, cipher: Cipher, title: String, onOk: (Cipher) -> Unit) {
    val p = BiometricPrompt(
        activity, ContextCompat.getMainExecutor(activity),
        object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                result.cryptoObject?.cipher?.let(onOk)
            }
        },
    )
    val info = BiometricPrompt.PromptInfo.Builder()
        .setTitle(title)
        .setNegativeButtonText("Use password")
        .setAllowedAuthenticators(BIOMETRIC_STRONG)
        .build()
    p.authenticate(info, BiometricPrompt.CryptoObject(cipher))
}
