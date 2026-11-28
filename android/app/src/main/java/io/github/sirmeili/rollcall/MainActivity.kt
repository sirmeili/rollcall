package io.github.sirmeili.rollcall

import android.os.Bundle
import com.getcapacitor.BridgeActivity

class MainActivity : BridgeActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        registerPlugin(RollCallPlugin::class.java)
        super.onCreate(savedInstanceState)
    }
}
