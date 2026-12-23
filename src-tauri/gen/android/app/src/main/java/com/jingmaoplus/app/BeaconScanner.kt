package com.jingmaoplus.app

import android.Manifest
import android.app.Activity
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothManager
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale

/**
 * iBeacon 扫描器（打卡定位用）。
 * 解析标准 iBeacon 广播（Apple 0x004C，前缀 02 15），收集 UUID/Major/Minor/RSSI。
 */
object BeaconScanner {
    const val REQ_CODE = 0x4B51

    private var scanning = false
    private var callback: ScanCallback? = null
    private var lastActivity: Activity? = null
    private val found = LinkedHashMap<String, MutableMap<String, Any>>()
    /** 诊断用：记录所有扫描到的 BLE 设备（不限 iBeacon） */
    private val raw = LinkedHashMap<String, MutableMap<String, Any>>()

    private fun adapter(activity: Activity): BluetoothAdapter? =
        (activity.getSystemService(Context.BLUETOOTH_SERVICE) as? BluetoothManager)?.adapter

    private fun requiredPermissions(): Array<String> =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            arrayOf(Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT)
        } else {
            arrayOf(Manifest.permission.ACCESS_FINE_LOCATION)
        }

    @JvmStatic
    fun hasPermissions(activity: Activity): Boolean =
        requiredPermissions().all {
            ContextCompat.checkSelfPermission(activity, it) == PackageManager.PERMISSION_GRANTED
        }

    /** 当前状态：0=正常可用 1=权限未授予 2=蓝牙未开启 3=设备不支持 */
    @JvmStatic
    fun status(activity: Activity): Int {
        if (!activity.packageManager.hasSystemFeature(PackageManager.FEATURE_BLUETOOTH_LE)) return 3
        val adapter = try {
            adapter(activity)
        } catch (_: SecurityException) {
            null
        } ?: return 3
        if (!hasPermissions(activity)) return 1
        val enabled = try {
            adapter.isEnabled
        } catch (_: SecurityException) {
            false
        }
        if (!enabled) return 2
        return 0
    }

    /** 主动请求权限（返回 0=已有权限 1=已弹窗） */
    @JvmStatic
    fun requestPermission(activity: Activity): Int {
        lastActivity = activity
        if (hasPermissions(activity)) return 0
        ActivityCompat.requestPermissions(activity, requiredPermissions(), REQ_CODE)
        return 1
    }

    /** 0=扫描已开始 1=权限未授予（不弹窗，与 status() 一致） 2=蓝牙未开启 3=设备不支持 */
    @JvmStatic
    fun start(activity: Activity): Int {
        lastActivity = activity
        if (!activity.packageManager.hasSystemFeature(PackageManager.FEATURE_BLUETOOTH_LE)) return 3
        val adapter = try {
            adapter(activity)
        } catch (_: SecurityException) {
            null
        } ?: return 3
        if (!hasPermissions(activity)) {
            // 打卡流程不弹权限框（干扰 GPS 定位），权限由系统设置或独立请求处理；
            // 返回 1（权限未授予）与 status() 编码一致，便于诊断区分权限/开关问题
            return 1
        }
        val enabled = try {
            adapter.isEnabled
        } catch (_: SecurityException) {
            false
        }
        if (!enabled) return 2
        if (scanning) return 0
        val scanner = try {
            adapter.bluetoothLeScanner
        } catch (_: SecurityException) {
            null
        } ?: return 3
        synchronized(found) { found.clear() }
        synchronized(raw) { raw.clear() }
        val cb = object : ScanCallback() {
            override fun onScanResult(callbackType: Int, result: ScanResult) {
                parse(result)
            }

            override fun onBatchScanResults(results: MutableList<ScanResult>) {
                results.forEach { parse(it) }
            }
        }
        callback = cb
        val settings = ScanSettings.Builder()
            .setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY)
            .setReportDelay(0)
            .build()
        try {
            scanner.startScan(null, settings, cb)
        } catch (_: SecurityException) {
            callback = null
            return 3
        }
        scanning = true
        return 0
    }

    /** 停止扫描并返回 JSON 数组（按 RSSI 从强到弱） */
    @JvmStatic
    fun stop(): String {
        val activity = lastActivity
        try {
            if (scanning && activity != null && hasPermissions(activity)) {
                val adapter = adapter(activity)
                callback?.let { adapter?.bluetoothLeScanner?.stopScan(it) }
            }
        } catch (_: Exception) {
        }
        scanning = false
        callback = null
        val arr = JSONArray()
        synchronized(found) {
            found.values.sortedByDescending { (it["rssi"] as? Int) ?: -999 }.forEach { m ->
                arr.put(JSONObject(m))
            }
            found.clear()
        }
        return arr.toString()
    }

    @JvmStatic
    fun isScanning(): Boolean = scanning

    /** 诊断：所有扫描到的 BLE 设备（JSON 数组） */
    @JvmStatic
    fun getDiagnostics(): String {
        val arr = JSONArray()
        synchronized(raw) {
            raw.values.sortedByDescending { (it["rssi"] as? Int) ?: -999 }.forEach { m ->
                arr.put(JSONObject(m))
            }
        }
        return arr.toString()
    }

    /** 查看当前已收集的信标（不停止扫描） */
    @JvmStatic
    fun getBeacons(): String {
        val arr = JSONArray()
        synchronized(found) {
            found.values.sortedByDescending { (it["rssi"] as? Int) ?: -999 }.forEach { m ->
                arr.put(JSONObject(m))
            }
        }
        return arr.toString()
    }

    /** 权限弹窗返回后调用：已授权则自动开始扫描 */
    @JvmStatic
    fun onPermissionResult() {
        val activity = lastActivity ?: return
        if (hasPermissions(activity)) {
            scanning = false
            start(activity)
        }
    }

    private fun parse(result: ScanResult) {
        val record = result.scanRecord
        // 诊断：先记录所有设备的基础信息（含非 iBeacon）
        try {
            val address = try {
                result.device.address ?: ""
            } catch (_: SecurityException) {
                ""
            }
            val name = try {
                record?.deviceName ?: result.device.name ?: ""
            } catch (_: SecurityException) {
                ""
            }
            val info = mutableMapOf<String, Any>(
                "address" to address,
                "name" to name,
                "rssi" to result.rssi
            )
            if (record != null) {
                val mfrIds = record.manufacturerSpecificData
                if (mfrIds != null && mfrIds.size() > 0) {
                    val ids = mutableListOf<String>()
                    for (i in 0 until mfrIds.size()) {
                        ids.add(String.format(Locale.US, "0x%04X", mfrIds.keyAt(i)))
                    }
                    info["mfrIds"] = ids.joinToString(",")
                }
                val beaconData = record.getManufacturerSpecificData(0x004C)
                info["isIBeacon"] = beaconData != null && beaconData.size >= 23 &&
                    (beaconData[0].toInt() and 0xFF) == 0x02 &&
                    (beaconData[1].toInt() and 0xFF) == 0x15
            }
            synchronized(raw) {
                raw[address.ifEmpty { "$name|${result.rssi}" }] = info
            }
        } catch (_: Exception) {
        }

        val record2 = record ?: return
        val data = record2.getManufacturerSpecificData(0x004C) ?: return
        if (data.size < 23) return
        if ((data[0].toInt() and 0xFF) != 0x02 || (data[1].toInt() and 0xFF) != 0x15) return
        val bytes = data.copyOfRange(2, 18)
        val sb = StringBuilder()
        for (i in bytes.indices) {
            if (i == 4 || i == 6 || i == 8 || i == 10) sb.append('-')
            sb.append(String.format(Locale.US, "%02x", bytes[i].toInt() and 0xFF))
        }
        val major = ((data[18].toInt() and 0xFF) shl 8) or (data[19].toInt() and 0xFF)
        val minor = ((data[20].toInt() and 0xFF) shl 8) or (data[21].toInt() and 0xFF)
        val address = try {
            result.device.address ?: ""
        } catch (_: SecurityException) {
            ""
        }
        val item = mutableMapOf<String, Any>(
            "uuid" to sb.toString(),
            "major" to major,
            "minor" to minor,
            "rssi" to result.rssi,
            "txpower" to data[22].toInt(),
            "address" to address,
            "name" to (record2.deviceName ?: "")
        )
        synchronized(found) {
            found[sb.toString() + "|" + major + "|" + minor] = item
        }
    }
}
