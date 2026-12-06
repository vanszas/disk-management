-keep class dev.diskmanagement.mobile.Treemap { *; }
-keep class dev.diskmanagement.mobile.NativeCore { *; }
-keep class dev.diskmanagement.mobile.DiskWidgetProvider { *; }
-keep class dev.diskmanagement.mobile.StorageWatchdogWorker { *; }
-keep class dev.diskmanagement.mobile.PreviewProvider { *; }
-keepclasseswithmembernames,includedescriptorclasses class * {
    native <methods>;
}
-dontwarn java.awt.**
-dontwarn javax.swing.**
